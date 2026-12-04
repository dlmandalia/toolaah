#![cfg(feature = "postgres")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.00i M18 Postgres side: [`PgHandoverStore`] and the [`PgDelivery`] adapter (03-hld-modules §2
//! M18; 04-lld/02-shared-files §5.2).
//!
//! Scope: [`PgHandoverStore`] implements `HandoverStore` on sql/0003 `allocation` and appends the M02
//! ledger event last (ADR-017). [`PgDelivery`] implements `DeliveryService` by delegating `handover`
//! to `Handover<PgHandoverStore>` and `extra_short` to `ExtraShort<E>` over a store the caller
//! supplies. Every statement is a `&'static str` with bound `Param`s run through the caller's `Tx`;
//! nothing here opens, commits or rolls back a transaction, and no `sqlx` type is used.
//!
//! Lock order (04-lld/00-contracts-db-ledger §3; contracts/sql/lock_order.txt): `lock` share-locks
//! every distinct `trade` of the ids ascending ([`crate::cut_fence::TRADE_SHARE_SQL`]), then locks
//! each `allocation` `FOR UPDATE` in ascending id order. `ledger_head` comes last, in the ledger's
//! `append` at the end of `release`.
//!
//! Gaps (evidence/U2.00i/defects.md):
//! - No Postgres `ExtraShortStore`: the frozen schema has no extra bill, invoice extra-weight rate,
//!   delivery-day rate, rate basis or settled flag, and this unit adds no migration.
//! - No Postgres `FenceStore`: `Tx` returns one `bigint` per query, so
//!   [`crate::cut_fence::ALLOC_LOCK_RECHECK_SQL`] (5 columns, many rows) cannot be read through it.

mod handover;
mod service;

pub use handover::PgHandoverStore;
pub use service::PgDelivery;
