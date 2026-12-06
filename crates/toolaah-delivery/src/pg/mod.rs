#![cfg(feature = "postgres")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.00i M18 Postgres side: [`PgHandoverStore`] and the [`PgDelivery`] adapter (03-hld-modules §2
//! M18; 04-lld/02-shared-files §5.2). CR-069 adds [`PgExtraShortStore`] and [`PgCarrySettleAskHook`].
//!
//! Scope: [`PgHandoverStore`] implements `HandoverStore` on sql/0003 `allocation` and appends the M02
//! ledger event last (ADR-017). [`PgDelivery`] implements `DeliveryService` by delegating `handover`
//! to `Handover<PgHandoverStore>` and `extra_short` to `ExtraShort<E>` over a store the caller
//! supplies. [`PgExtraShortStore`] is that store on sql/0003 `trade` and the 0209 `closed_short_at`
//! stamp: it locks and reads the trade, so exact weight, short-not-final and the FR-56 final short
//! work; its `extra_rates` and `save` return the fixed [`EXTRA_BILLING_CLOSED`] `VALIDATION`.
//! [`PgCarrySettleAskHook`] opens the 0210 carry/settle ask (txn.md §3) with the LKS Delivery JID
//! ([`FR60_DELIVERY_JID_KEY`]) and the issuer ([`DEFAULT_ISSUER_KEY`]) read from `Settings` on each
//! call; a missing or bad key is `VALIDATION` before any statement. Every statement is a
//! `&'static str` with bound `Param`s run through the caller's `Tx`; nothing here opens, commits or
//! rolls back a transaction, and no `sqlx` type is used.
//!
//! Lock order (04-lld/00-contracts-db-ledger §3; contracts/sql/lock_order.txt): `lock` share-locks
//! every distinct `trade` of the ids ascending ([`crate::cut_fence::TRADE_SHARE_SQL`]), then locks
//! each `allocation` `FOR UPDATE` in ascending id order. `ledger_head` comes last, in the ledger's
//! `append` at the end of `release`. `extra_short` locks `trade` first, then the hook takes `series`,
//! inserts the `ask` and the `outbox` row.
//!
//! Gaps (evidence/U2.00i/defects.md, evidence/CR-069/defects.md):
//! - The EXTRA_BILLED leg is closed until U2.61 lands `invoice_line`: delivered above the trade qty
//!   is the [`EXTRA_BILLING_CLOSED`] `VALIDATION` and writes nothing.
//! - `delivery_net_trade` (read by the CR-060 net-member check) is not on main, so on a schema from
//!   main alone a final short is `INTERNAL` with nothing written until U2.61's 0214 lands.
//! - `TradeRow.rate` (`None`) and `rate_basis` (one base unit) are placeholders; no leg on main uses
//!   them for money.
//! - No Postgres `FenceStore`: `Tx` returns one `bigint` per query, so
//!   [`crate::cut_fence::ALLOC_LOCK_RECHECK_SQL`] (5 columns, many rows) cannot be read through it.

mod carry_settle_hook;
mod extra_short_store;
mod handover;
mod service;

pub use carry_settle_hook::{
    ASK_SERIES_LOCK_BIGINT_SQL, DEFAULT_ISSUER_KEY, FR60_DELIVERY_JID_KEY, PgCarrySettleAskHook,
};
pub use extra_short_store::{
    EXTRA_BILLING_CLOSED, EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE, PgExtraShortStore,
};
pub use handover::PgHandoverStore;
pub use service::PgDelivery;
