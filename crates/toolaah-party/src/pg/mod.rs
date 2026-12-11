#![cfg(feature = "postgres")]
//! U2.00a M05 Postgres stores, JID reader and `PartyService` adapter (04-lld/12-delta-u2-00-split.md;
//! contracts/sql/0002_party.sql, 0202_party_contact.sql; 03-hld-modules §2 M05).
//!
//! `PgPartyStore`, `PgContactStore`, `PgNumberStore` and `PgSendSwitchStore` implement the M05 store
//! seams over a `PgPool`; `PgJidReader` runs the `jid_lookup` reads on a borrowed connection;
//! `PgPartyService` is the `toolaah_ports::PartyService` over `PartyCore` and `add_number`, plus the
//! `party_alias` write that has no seam (evidence/U2.00a/defects.md (c)).
//!
//! Transactions and lock order (04-lld/00-contracts-db-ledger.md §3): a method that runs more than
//! one statement opens one READ COMMITTED transaction from `pool.begin()` and commits only on
//! success, so every `Err` writes nothing. A write that touches `party` runs the conditional
//! `UPDATE party … WHERE id = $1 AND version = $2` first (it takes the party row lock) and writes
//! the child rows (`party_role`, `party_gst_co`, `party_number`, `party_alias`) after it;
//! `insert_party` inserts the `party` row before its roles. No table earlier in the total order is
//! touched after `party`. There is no row-lock clause: the conditional update is the lock.
//!
//! Errors (04-lld/00-error-codes.md §1-§3; the table of `toolaah-db/src/db/error.rs`): a pool
//! timeout and `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED`, a `party_id` foreign-key
//! violation is `NOT_FOUND`, the `code`/`wa_number`/`alias_norm` unique violations are the core's
//! `VALIDATION` field errors, and the rest is `INTERNAL`. Details are fixed strings; no DB message,
//! SQL or bound value reaches an `Error`. Every statement is a static string with bound values.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod contacts;
mod error;
mod jid;
mod numbers;
mod party;
mod send_switch;
mod service;

pub use contacts::PgContactStore;
pub use jid::PgJidReader;
pub use numbers::PgNumberStore;
pub use party::PgPartyStore;
pub use send_switch::PgSendSwitchStore;
pub use service::PgPartyService;
