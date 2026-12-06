#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.62 M18 delivery txn for silver DO final deliveries: handover, net credit and new nets in one
//! transaction (12-delta-v061-txn.md §1, §3; -data.md §0, §1; -guards.md §1; -api.md §1-§2;
//! FR-163; ADR-017 F8).
//!
//! [`DeliveryNet::deliver`] takes the DO id as an argument and runs txn §3 steps 0-12:
//!
//! 0. `Idem::claim` before BEGIN (`Done` is the stored NFR-17 200, no txn); in the txn,
//!    `lock_timeout` 1 s and the `msg_claim` attempt fence (`CLAIM_LEASE_LOST`).
//! 1. Unlocked pre-read: `$cand` (peti, sell, in `final_trades`, some `d_i <> 0`, not a member of
//!    an AWAIT_PICK / CARRIED net: R-1 b), `$lock_set` (`$cand`, every delivery trade, the members
//!    of their live nets) and `$nets` (those live nets, PD included).
//! 2. ONE trade lock statement over `$lock_set` ([`TRADE_LOCK_SQL`]), then the same reads again. A
//!    changed `$cand` or `$nets` drops the txn and retries once; a second change is 3004. A 40P01
//!    is retried once the same way; a lock timeout is 3004.
//! 3. Under trade X, before any write: a PD net is 2030 (R-1); a net already on (DO, party, sell,
//!    commodity) of a `$cand` group is 2033 (R-5 fast path).
//! 4. One lock statement for the allocations, the `handover::flow::plan` state checks (2005,
//!    VALIDATION, NOT_FOUND) and the DO stamp check (another DO is 2024, A20), then one release per
//!    allocation that sets RELEASED, `delivery_date`, `do_id` and `version + 1`. No receipt or bar
//!    write: the handover on main writes neither.
//! 5. Credit (R-1 a): ONE net lock statement ([`NET_LOCK_SQL`]); running `rem_t` / `add_t` /
//!    `p_rem`; FULFILLED when `p_rem` reaches 0. `receipt_id` holds the DO id.
//! 6. New nets in `ORDER BY party_id, commodity_id` (m7): the net INSERT has no conflict clause and
//!    no save point around it, then the members, then the invoice link when the DO's chain exists.
//! 7. FR-55 through the [`NetFr55`] seam for every delivery trade with `extra_t > 0` except the
//!    members of this txn's new nets (M3). Nothing writes `delivery_net*` after it (m11a).
//! 8. `series`: the ASK series upsert and lock once, one bump per new ask.
//! 9. The new net asks by sign (`net_fix` / `carry_settle`, `payload` = `{net_id}`); 0 rows is
//!    INTERNAL (m3). The `carry_settle` ask of a net moved SP > FULFILLED at step 5 expires
//!    ([`NET_ASK_EXPIRE_SQL`], the only expiry writer here, m11c).
//! 10. No outbox row of its own.
//! 11. `Idem::finish` with the stored 200.
//! 12. The `allocation.handover` event (the `PgHandoverStore` shape), then the seam's events, as
//!     the last calls; COMMIT (`trg_dn_sums`).
//!
//! The order is [`DELIVERY_NET_PATH`] in `contracts/sql/lock_order.txt` slots.
//!
//! Scope (data §0): only peti (`allocation.package_qty IS NOT NULL`), sell, FR-56 final trades
//! become net members. Gold, buy, non-final and all-`d_i = 0` allocations are only released and
//! stamped, as today. Finality is the caller's input (`final_trades`).
//!
//! Errors: every refusal drops the txn uncommitted, so nothing is written. [`map_error`] is the
//! one error map (api §2): the `Tx` port has no SQLSTATE, so 23505 on
//! `delivery_net_do_party_side_commodity_key` (2033), `toolaah:net_immut` (2024), the 0209
//! `2028 TRADE_CLOSED_SHORT` and `toolaah:net_sums` (INTERNAL) are read from `Error.detail`. The
//! codes are crate-local on [`DeliveryNetError`]; `ErrorCode` has no 2024 / 2028 / 2030 / 2033.
//!
//! Wiring (CR-076): `pg::PgDelivery::handover` runs this flow when its delivery-net flag is on
//! (`with_delivery_net` with `enabled`; off by default and never turned on in the repo). It takes
//! the DO from the allocations' stamped `do_id`, the key from `WriteCtx.msg_id` and as final the
//! trades with no booked allocation left. The production FR-55 seam is `pg::PgNetFr55`, which always
//! refuses with `EXTRA_BILLING_CLOSED`; the real writer (the CR-064 invoice line, `excess_entry`,
//! EXTRA_BILLED) is its own CR. `DeliveryService` is unchanged.

mod error;
mod flow;
mod read;
mod seam;
mod sql;

pub use error::{
    DeliveryNetError, NET_IMMUT_RULE, NET_KEY_CONSTRAINT, NET_SUMS_RULE, TRADE_CLOSED_SHORT_RULE,
    map_error,
};
pub use flow::{DeliveryNet, DeliveryNetReq};
pub use seam::{Fr55Extra, NetFr55};
pub use sql::*;

pub use crate::carry_settle_ask::StepMode;

/// Settings key of the LKS Delivery group JID, a JSON string (same key as
/// `pg::FR60_DELIVERY_JID_KEY`, which is behind the `postgres` feature).
pub const FR60_DELIVERY_JID_KEY: &str = "fr60_delivery_jid";
/// Settings key of the issuer whose ASK series numbers the net ask (same key as
/// `pg::DEFAULT_ISSUER_KEY`).
pub const DEFAULT_ISSUER_KEY: &str = "default_issuer";

/// txn §3 in `contracts/sql/lock_order.txt` slot names (do not re-sequence): the fence, the ONE
/// trade lock, the allocation lock and release, the ONE net lock, credit rows and FULFILLED, the
/// new nets with their members and invoice link, the FR-55 seam's writes, the ASK series, the net
/// asks and the expiry, then the events at `ledger_head`. `Idem::finish` updates the `msg_claim` row
/// the fence holds. Steps that do not apply are skipped, never reordered.
pub const DELIVERY_NET_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("allocation", StepMode::ForUpdate),
    ("allocation", StepMode::Update),
    ("delivery_net", StepMode::ForUpdate),
    ("delivery_net", StepMode::Insert),
    ("delivery_net", StepMode::Update),
    ("delivery_net", StepMode::Insert),
    ("excess_entry", StepMode::Insert),
    ("series", StepMode::Insert),
    ("series", StepMode::ForUpdate),
    ("series", StepMode::Update),
    ("ask", StepMode::Insert),
    ("ask", StepMode::Update),
    ("ledger_head", StepMode::Append),
];
