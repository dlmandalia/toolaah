//! CR-091 (issue #684): holdout tests for the `toolaah_app` grants on
//! `do_number`, `note_number` and `settlement` (the `0224_*` grants
//! migration, or the next free number at rebase time).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product crate is linked: the product here is a SQL
//! file in `contracts/sql/`, and the statements under test are the ones the
//! spec lists for the DO pack, note issue and settle paths.
//!
//! The CR-091 migration is found by content, not by number: the one file
//! numbered after 0222 whose statements grant on any of the three tables.
//!
//! Two groups:
//! - `s*`: static checks of the migration file. No database. Always run.
//! - `d*`: Postgres. `#[ignore]`d under a plain `cargo test`; they need
//!   `TOOLAAH_TEST_PG_URL` (a PG16 superuser URL, so each test can create
//!   its own database and `SET ROLE toolaah_app`) and fail, not skip, when it
//!   is unset. Fixtures are seeded on the owner connection; every statement
//!   under test runs on a connection whose `current_user` is `toolaah_app`
//!   and which is not a superuser. Run:
//!   `TOOLAAH_TEST_PG_URL=... cargo test -p toolaah-e2e --lib cr_091 -- --include-ignored`

#[cfg(test)]
mod db;

#[cfg(test)]
mod migration;

#[cfg(test)]
mod tests;
