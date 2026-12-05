#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err is allowed here.
#![allow(clippy::result_large_err)]
//! U2.00g M14 Postgres stores and the `Series` adapter (03-hld-modules §2 M14;
//! 04-lld/12-delta-u2-00-split.md). Built only with `--features postgres`; nothing is wired into
//! core-bin until U2.00z.
//!
//! - [`PgStorage`] is the `Storage` seam under `DocStoreImpl` on sql/0004 `asset`, `asset_chunk`,
//!   `doc` and `doc_version`. Each method is its own transaction on the pool.
//! - [`PgSeriesStore`], [`PgSeries`] and [`PgExtraBilledStore`] run only in the caller's `Tx`:
//!   they never open a transaction or a connection and never commit.
//!
//! Lock order (contracts/sql/lock_order.txt; 04-lld/00-contracts-db-ledger §3): `version_tx` locks
//! `doc` before it writes `doc_version`, and `lock_next_no` locks `series`. No other statement here
//! takes a row lock.
//!
//! Errors: sqlx errors map as in `toolaah-db` (deadlock and serialization failure are
//! `RETRY_EXHAUSTED`, `lock_timeout` and pool timeout are `BUSY`, the rest is `INTERNAL`,
//! 04-lld/00-error-codes §2). That adapter maps a unique violation (23505) to `INTERNAL`, so a clash
//! on a version or series number is found with `ON CONFLICT DO NOTHING` and a zero row count.
//! Error details are fixed strings, never the sqlx message, SQL text or a bound value.
//!
//! Every statement is a string literal with bound `$n` parameters.

mod error;
mod extra_billed;
mod series;
mod storage;

pub use extra_billed::PgExtraBilledStore;
pub use series::{PgSeries, PgSeriesStore};
pub use storage::PgStorage;

use toolaah_ports::{DocKind, DocState, Error, ErrorCode};

use crate::docstore::AssetState;

/// sql/0004 `doc.kind` and `series.kind` text.
fn kind_text(kind: DocKind) -> Result<&'static str, Error> {
    match kind {
        DocKind::Do => Ok("DO"),
        DocKind::Proforma => Ok("PROFORMA"),
        DocKind::Allotment => Ok("ALLOTMENT"),
        DocKind::PackingList => Ok("PACKING_LIST"),
        DocKind::AuthorityLetter => Ok("AUTHORITY_LETTER"),
        _ => Err(Error::new(ErrorCode::Internal, "unknown doc kind")),
    }
}

/// sql/0004 `doc_version.state` text.
fn state_text(state: DocState) -> Result<&'static str, Error> {
    match state {
        DocState::Draft => Ok("DRAFT"),
        DocState::Issued => Ok("ISSUED"),
        DocState::Superseded => Ok("SUPERSEDED"),
        DocState::Sent => Ok("SENT"),
        _ => Err(Error::new(ErrorCode::Internal, "unknown doc state")),
    }
}

/// sql/0004 `asset.state` from its text.
fn asset_state(text: &str) -> Result<AssetState, Error> {
    match text {
        "UPLOADING" => Ok(AssetState::Uploading),
        "COMPLETE" => Ok(AssetState::Complete),
        _ => Err(Error::new(ErrorCode::Internal, "unknown asset state")),
    }
}
