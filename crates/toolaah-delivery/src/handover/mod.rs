#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U1.40 M18 physical handover (03-hld-modules §2 M18; 02-prd FR-79, FR-80).
//!
//! `Handover::handover` has the `DeliveryService::handover` signature. It sets each named
//! allocation to `RELEASED` with `delivery_date` = the handover date passed in, never the DO or
//! invoice date (FR-79). All rows change in one transaction, or none do.
//!
//! No delivery status is stored or returned here. `trade_delivery_v` (sql/0003) derives the trade
//! status from the weight of `RELEASED`/`RECEIVED` rows, so a sent DO (`COMMITTED`) or an invoice
//! (`BILLED`) never delivers a trade; only a handover does (FR-80; ADR-004).
//!
//! Flow: validate the ids (non-empty, no repeats), sort them, `Db::tx`, `HandoverStore::lock` the
//! rows `FOR UPDATE` in id order (allocation sits after `bar` and before `ledger_head` in the lock
//! order, 04-lld/00-contracts-db-ledger §3), check every row is `COMMITTED` or `BILLED`, then
//! `HandoverStore::release` and commit. Any error drops the transaction uncommitted. A row already
//! `RELEASED`/`RECEIVED` gives `RELEASED_LOCKED`, so a recorded handover date is never overwritten.
//!
//! Storage goes through the `HandoverStore` seam. Its SQL implementation lives in U2.06, which also
//! appends the M02 ledger event last in the same transaction (ADR-017). `extra_short` (U1.41) and
//! the joint `impl DeliveryService` that delegates here live elsewhere.

mod flow;
mod store;

pub use flow::Handover;
#[cfg(feature = "postgres")]
pub(crate) use flow::sorted_ids;
pub use store::{AllocState, HandoverRow, HandoverStore, Release};
