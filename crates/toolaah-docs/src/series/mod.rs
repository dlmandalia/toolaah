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
//! U1.28 M14 `Series::next`: document numbers per (issuer, kind, fy) (FR-47, FR-99; 03-hld-modules §2 M14).
//!
//! Numbering rules:
//! - The key is (`issuer_id`, `kind`, `fy`), one `series` row each (sql/0004 `unique (issuer_id, kind, fy)`).
//! - `next_no` is the number the next call returns: a seed of 78 means the last used number was 77.
//! - A key with no row starts at 1: `next` inserts `next_no = 2` and returns 1.
//! - `next_no` only goes up by one per call; a number is never handed out twice, including after its
//!   document is cancelled or edited (the `-R1`/`-R2` suffix belongs to the DO units).
//! - `fy` is used as given; it is not parsed or derived here.
//!
//! Storage is injected through [`SeriesStore`]. The integrator wires it to Postgres in the caller's
//! txn: lock/read is `SELECT next_no FROM series WHERE ... FOR UPDATE`, and a unique-key violation
//! (23505) on insert maps to `SERIES_CONFLICT`. The integrator's `impl toolaah_ports::Series`
//! delegates to [`SeriesNumbers::next`].
//!
//! Lock order (04-lld/01-budgets-common F8): `series` comes after doc/doc_version and before
//! ask, setting and ledger_head. No slow work happens while the row is locked: `next` does only
//! the lock/read and the one write.

use std::future::Future;

use toolaah_ports::{DocKind, Error, ErrorCode, Tx};
use toolaah_types::IssuerId;

/// Store for `series` rows, used inside the caller's txn. A real store maps a unique-key
/// violation on insert to [`ErrorCode::SeriesConflict`]. There is no operation that deletes a row,
/// lowers the counter or sets it outside [`SeriesNumbers::next`].
pub trait SeriesStore: Sync {
    /// Locks the row for the key and reads its `next_no`; `Ok(None)` when no row exists.
    fn lock_next_no(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> impl Future<Output = Result<Option<i32>, Error>> + Send;

    /// Inserts a new row for the key with `next_no`.
    fn insert_row(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Writes `next_no` to the row locked by [`SeriesStore::lock_next_no`].
    fn write_next_no(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> impl Future<Output = Result<(), Error>> + Send;
}

/// `Series::next` logic over an injected [`SeriesStore`].
pub struct SeriesNumbers<S> {
    store: S,
}

impl<S: SeriesStore> SeriesNumbers<S> {
    /// Wraps a store.
    pub fn new(store: S) -> SeriesNumbers<S> {
        SeriesNumbers { store }
    }

    /// Next number from the locked series row in the caller's txn. Never commits or opens a txn.
    /// Any store error is returned unchanged with no further store call.
    pub async fn next(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> Result<i32, Error> {
        match self.store.lock_next_no(tx, issuer_id, kind, fy).await? {
            Some(n) => {
                let after = n
                    .checked_add(1)
                    .ok_or_else(|| Error::new(ErrorCode::Internal, "series next_no overflow"))?;
                self.store
                    .write_next_no(tx, issuer_id, kind, fy, after)
                    .await?;
                Ok(n)
            }
            None => {
                self.store.insert_row(tx, issuer_id, kind, fy, 2).await?;
                Ok(1)
            }
        }
    }
}
