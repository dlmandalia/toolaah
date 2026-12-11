//! CR-070 (issue #615, owner M21 `toolaah-outbox`): holdout tests for the
//! kind-scoped outbox claim, `PgOutboxStore::for_kinds(pool, &[&str])`.
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. The product is driven through its public API
//! (`PgOutboxStore`, the `OutboxStore` trait); row state is read back with
//! plain SQL, including `xmin` / `xmax`, so a foreign-kind row that a scoped
//! claim locked, or claimed and then released, is seen as touched.
//!
//! Two groups:
//! - `h0*`: constructor validation. No database: the pool is built with
//!   `connect_lazy` against an address nothing listens on. Always run.
//! - `h1*`: Postgres. `#[ignore]`d under a plain `cargo test`; they need
//!   `TOOLAAH_TEST_DB_URL` (a role that may `CREATE SCHEMA`) and fail, not
//!   skip, when it is unset. Each test makes its own schema holding a copy of
//!   `outbox` (`LIKE outbox INCLUDING ALL`, so the contract CHECKs apply) and
//!   points the store's pool at it through `search_path`, so tests never see
//!   each other's rows. Run:
//!   `TOOLAAH_TEST_DB_URL=... cargo test -p toolaah-e2e --lib cr_070 -- --include-ignored`

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod db;

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests;
