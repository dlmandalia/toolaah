//! CR-208 M27 `sheet_import`: the PostgreSQL-backed sheet importer (02-prd FR-41, FR-74, FR-87;
//! NFR-8; ADR-014, ADR-052; U4.02 reconciliation).
//!
//! The `sheet_import` binary (`src/bin/sheet_import.rs`, `postgres` feature) is a thin wrapper:
//! - [`parse_args`]: the command line (`USAGE`).
//! - [`load_config`]: `site.toml` through `FileSiteConfig`, the password from `db.password_file`
//!   only, the user from `db.url` (or `toolaah_app`) and `standbys_needed` from `db.sync_mode`.
//!   No environment variable is read.
//! - [`guard`]: an apply on any `site` other than `test` needs `--confirm-prod`.
//! - [`load_inputs`]: the four CSV files through the shared `csv` reader, each row parsed and
//!   hashed ([`content_hash`]); a bad row is a [`Rejection`], a bad file is an error.
//! - `run` (`postgres` feature): one `PgTx` (deadline 180 s) holding every write in the order
//!   legal entities and parties, contacts, vaults, trades, old-excess notes, `sheet_import_row`
//!   keys, ledger events (`ledger_head` last), then the reconciliation. Only a clean apply
//!   commits; a dry run, a rejected row or a mismatch drops the txn.
//! - [`Report`]: the markdown and JSON reconciliation report, kg totals in integers of 1e-8 g.
//!
//! **Idempotency.** Every imported row has a `sheet_import_row` key (`contracts/sql/0232`): the same
//! key and hash skips the row, the same key and a different hash rejects it.
//!
//! **SQL.** Every statement is a `&'static str` with bound parameters; no SQL text is built from
//! CSV content. A DB error is reported with fixed text only, never a sqlx message, SQL text or a
//! connection string.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod args;
mod config;
#[cfg(feature = "postgres")]
mod db;
mod input;
mod report;

pub use args::{Args, InputFiles, Mode, USAGE, parse_args};
pub use config::{ImportConfig, guard, load_config};
#[cfg(feature = "postgres")]
pub use db::{DbFailure, TX_DEADLINE, db_config, run};
pub use input::{
    BookingRow, ContactRow, Inputs, Parsed, PartyRow, Rejection, Table, VaultRow, content_hash,
    load_inputs,
};
pub use report::{EntityCounts, Group, InputFile, Mismatch, Report, RunResult, kg};

/// Clean run: a dry run with no rejected row and matching totals, or an apply that committed.
pub const EXIT_OK: u8 = 0;
/// Usage, config, password-file or input I/O error, or a production apply without
/// `--confirm-prod`.
pub const EXIT_USAGE: u8 = 2;
/// Database unreachable, or a database error.
pub const EXIT_DB: u8 = 3;
/// One or more rows rejected; nothing committed.
pub const EXIT_REJECTED: u8 = 4;
/// A reconciliation mismatch; nothing committed.
pub const EXIT_MISMATCH: u8 = 5;
