#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.00h M17 Postgres side of `toolaah-vault` (04-lld/12-delta-u2-00-split.md): the `vault`
//! table of contracts/sql/0004 behind [`PgVaultStore`], [`PgVaultLookup`] and
//! [`PgVaultDelivery`], the `toolaah_ports::VaultDelivery` adapter over
//! [`Delivery`](crate::delivery::Delivery).
//!
//! Every call is one bound-parameter statement in autocommit on the pool. No row locks are
//! taken: `vault` is not in `contracts/sql/lock_order.txt` (04-lld/00-contracts-db-ledger §3),
//! and nothing here updates a row. sqlx errors map to `BUSY`, `RETRY_EXHAUSTED` or `INTERNAL`
//! (04-lld/00-error-codes.md) with a fixed detail, never the sqlx text.
//!
//! [`PgVaultStore`] does not implement `VaultStore`: that trait is sync, sqlx is async, and this
//! crate has no runtime dependency to bridge them (blocking on a sqlx future inside the runtime
//! can also deadlock). It offers the same three operations as `async` methods; the gap is
//! `evidence/U2.00h/defects.md` row (a).

mod delivery;
mod error;
mod lookup;
mod store;

pub use delivery::PgVaultDelivery;
pub use lookup::PgVaultLookup;
pub use store::PgVaultStore;
