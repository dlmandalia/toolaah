//! CR-090 (issue #682; G-61-12; U3.32 defect D2): holdout tests for the
//! database guard that rejects a settle stamp larger than the real short on
//! `trade` (FR-17 identity `delivered + short_closed <= qty`).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product Rust is called: the guard is a migration in
//! `contracts/sql`, so the tests drive it with plain SQL against a fresh
//! database that has every `contracts/sql/*.sql` applied in sorted order.
//!
//! - Every test makes its own database (`CREATE DATABASE cr090_...`) on the
//!   cluster named by `TOOLAAH_TEST_PG_URL` (fallback `TOOLAAH_TEST_DB_URL`).
//!   The role must be a superuser: it applies the migrations as owner and
//!   `SET ROLE toolaah_app` for the app-side statements.
//! - All tests are `#[ignore]`d under a plain `cargo test`, and fail rather
//!   than skip when the URL is unset. Run:
//!   `TOOLAAH_TEST_PG_URL=postgres://postgres:...@127.0.0.1:5432/postgres \
//!    cargo test -p toolaah-e2e --lib cr_090 -- --include-ignored`

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod db;

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests;
