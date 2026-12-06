#![cfg(feature = "postgres")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.00i M18 Postgres side: [`PgHandoverStore`] and the [`PgDelivery`] adapter (03-hld-modules §2
//! M18; 04-lld/02-shared-files §5.2). CR-069 adds [`PgExtraShortStore`] and [`PgCarrySettleAskHook`].
//! CR-076 adds the delivery-net flag on [`PgDelivery`], [`PgNetFr55`] and [`map_net_error`].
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
//! rolls back a transaction except the flag-on pre-read below (`Db::tx`, dropped uncommitted), and
//! no `sqlx` type is used.
//!
//! Delivery-net flag (CR-076): off by default, and nothing in the repo turns it on.
//! `PgDelivery::with_delivery_net(true, idem, settings, fr55)` builds a `DeliveryNet` over the same
//! `Db` and `Ledger`; `handover` then refuses a missing `msg_id` (`VALIDATION` on `msg_id`) and the
//! v053 empty or repeated ids before any database access, reads each allocation's trade and stamped
//! `do_id` on a txn it drops uncommitted (unknown id `NOT_FOUND`; NULL or more than one DO
//! `VALIDATION` on `do_id`), takes as final every trade with no COMMITTED or BILLED allocation left
//! outside the ids ([`BOOKED_LEFT_SQL`]), and runs `DeliveryNet::deliver` keyed by `msg_id`.
//! [`map_net_error`] turns 2024 / 2028 / 2030 / 2033 into `RELEASED_LOCKED` with the code first in
//! `detail`. With the flag off `handover` is the v053 call and nothing else. [`PgNetFr55`] is the
//! production FR-55 seam: it always returns [`EXTRA_BILLING_CLOSED`], so an over-delivery on a
//! non-member trade rolls the handover back.
//!
//! Lock order (04-lld/00-contracts-db-ledger §3; contracts/sql/lock_order.txt): `lock` share-locks
//! every distinct `trade` of the ids ascending ([`crate::cut_fence::TRADE_SHARE_SQL`]), then locks
//! each `allocation` `FOR UPDATE` in ascending id order. `ledger_head` comes last, in the ledger's
//! `append` at the end of `release`. `extra_short` locks `trade` first, then the hook takes `series`,
//! inserts the `ask` and the `outbox` row. The flag-on pre-read takes no lock; the delivery txn
//! follows `crate::delivery_net::DELIVERY_NET_PATH`.
//!
//! Gaps (evidence/U2.00i/defects.md, evidence/CR-069/defects.md, evidence/CR-076/defects.md):
//! - The EXTRA_BILLED leg is closed: delivered above the trade qty is the [`EXTRA_BILLING_CLOSED`]
//!   `VALIDATION` and writes nothing, on `extra_short` and through [`PgNetFr55`] alike. The real
//!   FR-55 writer is its own CR.
//! - Nothing on main stamps `allocation.do_id` at release (CR-060), so a flag-on handover of
//!   unstamped allocations is `VALIDATION`; the flag stays off until that lands.
//! - The UI route does not pass the Idempotency-Key to the service, so a UI handover with the flag
//!   on is `VALIDATION` on `msg_id`.
//! - 2024 / 2028 / 2030 / 2033 reach callers as `RELEASED_LOCKED` until a ports CR adds them.
//! - The final trades are read before the delivery txn, so a booking between the pre-read and the
//!   txn can misjudge finality.
//! - `TradeRow.rate` (`None`) and `rate_basis` (one base unit) are placeholders; no leg on main uses
//!   them for money.
//! - No Postgres `FenceStore`: `Tx` returns one `bigint` per query, so
//!   [`crate::cut_fence::ALLOC_LOCK_RECHECK_SQL`] (5 columns, many rows) cannot be read through it.

mod carry_settle_hook;
mod extra_short_store;
mod handover;
mod net_fr55;
mod net_handover;
mod service;

pub use carry_settle_hook::{
    ASK_SERIES_LOCK_BIGINT_SQL, DEFAULT_ISSUER_KEY, FR60_DELIVERY_JID_KEY, PgCarrySettleAskHook,
};
pub use extra_short_store::{
    EXTRA_BILLING_CLOSED, EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE, PgExtraShortStore,
};
pub use handover::PgHandoverStore;
pub use net_fr55::PgNetFr55;
pub use net_handover::{BOOKED_LEFT_SQL, map_net_error};
pub use service::PgDelivery;
