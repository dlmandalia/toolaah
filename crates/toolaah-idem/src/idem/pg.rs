//! `PgClaimStore`: [`ClaimStore`] on `idempotency_key` (CR-108; ADR-028; contracts/sql/0223).
//!
//! One store serves one route: every statement filters on `route = <its route>`. Own txns
//! (`insert_or_read`, `take_over`, `release_own`) run on the pool with `SET LOCAL lock_timeout = '1s'`
//! and commit only on success, so every `Err` writes nothing. `finish` is one statement through the
//! caller's `Tx` and never commits it.
//!
//! The table has no lease or attempt columns (ADR-028), so: a `CLAIMED` row is stale once
//! `created_at + LEASE < now()` (DB time); take-over sets `created_at = now()` and `release_own` sets
//! it to `now() - LEASE`. `attempt_id` and `attempts` read as 1; the fence is the `state = 'CLAIMED'`
//! predicate on the DONE update, which runs under the row lock in the business txn, so of two
//! attempts that reach `finish` only the first to commit writes DONE. `expired` is empty and `fail`
//! writes nothing: the sweep never touches REST claims.
//!
//! Errors: a pool acquire timeout is [`StoreError::Busy`]; other sqlx errors are
//! [`StoreError::Other`] mapped as `toolaah-outbox/src/pg/error.rs` maps them (`55P03` `BUSY`,
//! `40001`/`40P01` `RETRY_EXHAUSTED`, the rest `INTERNAL`). No DB message, SQL or bound value
//! reaches an `Error`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, Transaction};
use toolaah_ports::{Clock, Error, ErrorCode, Mono, Param, StoredResult, Tx};

use super::LEASE;
use super::store::{ClaimRow, ClaimState, ClaimStore, Key, StoreError};

/// The route core-bin's REST store claims under: the contract keys replay on the key alone, so one
/// `/v1` namespace (CR-108).
pub const REST_ROUTE: &str = "/v1";

/// Own txns use `lock_timeout = 1 s`, as the other Postgres stores do.
const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '1s'";

/// New claim; returns a row only when this call inserted it.
const INSERT: &str = "INSERT INTO idempotency_key (key, route, request_hash, state) \
     VALUES ($1, $2, $3, 'CLAIMED') ON CONFLICT (key, route) DO NOTHING RETURNING 1";

/// The existing row and the lease left on it in microseconds (0 once stale); `$3` is `LEASE`.
const READ: &str = "SELECT state, request_hash, http_status, response, \
     (extract(epoch FROM greatest(interval '0', \
     created_at + $3 * interval '1 microsecond' - now())) * 1000000)::bigint \
     FROM idempotency_key WHERE key = $1 AND route = $2";

/// Take-over of a stale claim; `$3` is `LEASE`.
const TAKE_OVER: &str = "UPDATE idempotency_key SET created_at = now() \
     WHERE key = $1 AND route = $2 AND state = 'CLAIMED' \
     AND created_at + $3 * interval '1 microsecond' < now()";

/// DONE in the caller's txn. `$3`/`$5` say whether `$4`/`$6` hold a value; without one the column is
/// NULL (`Param` has no null).
const DONE: &str = "UPDATE idempotency_key SET state = 'DONE', \
     http_status = CASE WHEN $3 THEN $4::smallint END, \
     response = CASE WHEN $5 THEN convert_to($6, 'UTF8') END, \
     done_at = now() \
     WHERE key = $1 AND route = $2 AND state = 'CLAIMED'";

/// Makes own claims stale at once; `$3` is `LEASE`.
const RELEASE: &str = "UPDATE idempotency_key SET created_at = now() - $3 * interval '1 microsecond' \
     WHERE route = $1 AND key = ANY($2) AND state = 'CLAIMED'";

/// One row as [`READ`] returns it.
type Row = (String, Option<Vec<u8>>, Option<i16>, Option<Vec<u8>>, i64);

/// [`ClaimStore`] on `idempotency_key` for one route, over a lazy pool; `new` does no I/O.
#[derive(Clone)]
pub struct PgClaimStore {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    route: &'static str,
}

impl PgClaimStore {
    /// Store for `route` over `pool`; `clock` turns the DB lease left into a `Mono` deadline.
    pub fn new(pool: PgPool, clock: Arc<dyn Clock>, route: &'static str) -> PgClaimStore {
        PgClaimStore { pool, clock, route }
    }

    /// [`begin`] on this store's pool.
    async fn begin(&self) -> Result<Transaction<'static, Postgres>, StoreError> {
        begin(&self.pool).await
    }

    /// The stored row as a [`ClaimRow`]; `lease_until` is now plus the DB lease left.
    fn to_row(&self, key: &Key, row: Row) -> Result<ClaimRow, StoreError> {
        let (state, hash, status, response, left) = row;
        let request_hash = hash
            .map(|h| <[u8; 32]>::try_from(h.as_slice()))
            .transpose()
            .map_err(|_| other(internal("stored request hash is not 32 bytes")))?;
        let left = Duration::from_micros(u64::try_from(left).unwrap_or(0));
        let lease_until = self
            .clock
            .monotonic()
            .checked_add(left)
            .ok_or_else(|| other(internal("claim lease overflows the clock")))?;
        let (state, result) = match state.as_str() {
            "CLAIMED" => (ClaimState::InProgress, None),
            "DONE" => {
                let mut r = StoredResult::default();
                r.http_status = status
                    .map(u16::try_from)
                    .transpose()
                    .map_err(|_| other(internal("stored http status is negative")))?;
                r.result = response
                    .map(String::from_utf8)
                    .transpose()
                    .map_err(|_| other(internal("stored response is not UTF-8")))?;
                (ClaimState::Done, Some(r))
            }
            _ => return Err(other(internal("unknown idempotency_key state"))),
        };
        Ok(ClaimRow {
            key: *key,
            state,
            attempt_id: 1,
            attempts: 1,
            lease_until,
            request_hash,
            result,
        })
    }
}

#[async_trait]
impl ClaimStore for PgClaimStore {
    async fn insert_or_read(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError> {
        self.insert_or_read_owned(key, lease_until, request_hash)
            .await
            .map(|(row, _)| row)
    }

    /// `true` when the `INSERT ... ON CONFLICT DO NOTHING RETURNING 1` returned a row.
    async fn insert_or_read_owned(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<(ClaimRow, bool), StoreError> {
        let mut tx = self.begin().await?;
        let inserted: Option<i32> = sqlx::query_scalar(INSERT)
            .bind(key.as_str())
            .bind(self.route)
            .bind(request_hash.map(|h| h.as_slice()))
            .fetch_optional(&mut *tx)
            .await
            .map_err(store_err)?;
        let row: Row = sqlx::query_as(READ)
            .bind(key.as_str())
            .bind(self.route)
            .bind(lease_micros()?)
            .fetch_one(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        let mut row = self.to_row(key, row)?;
        if inserted.is_some() {
            row.lease_until = lease_until;
        }
        Ok((row, inserted.is_some()))
    }

    /// The `Mono` arguments and `count_attempt` are ignored: staleness is DB time on `created_at`.
    async fn take_over(
        &self,
        key: &Key,
        _now: Mono,
        _lease_until: Mono,
        _count_attempt: bool,
    ) -> Result<Option<i32>, StoreError> {
        let mut tx = self.begin().await?;
        let done = sqlx::query(TAKE_OVER)
            .bind(key.as_str())
            .bind(self.route)
            .bind(lease_micros()?)
            .execute(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok((done.rows_affected() == 1).then_some(1))
    }

    /// `attempt_id` is not compared; the `state = 'CLAIMED'` predicate is the fence.
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &Key,
        _attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError> {
        let params = [
            Param::Text(key.as_str().to_owned().into()),
            Param::Text(self.route.into()),
            Param::Bool(result.http_status.is_some()),
            Param::I64(result.http_status.map_or(0, i64::from)),
            Param::Bool(result.result.is_some()),
            Param::Text(result.result.unwrap_or_default().into()),
        ];
        let rows = tx
            .execute(DONE, &params)
            .await
            .map_err(|e| StoreError::Other(Box::new(e)))?;
        Ok(rows == 1)
    }

    /// Always empty, with no I/O: REST claims are never renewed or failed by the sweep.
    async fn expired(&self, _now: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        Ok(Vec::new())
    }

    /// Never writes: `idempotency_key` has no FAILED state (ADR-028).
    async fn fail(&self, _key: &Key, _now: Mono, _note: StoredResult) -> Result<bool, StoreError> {
        Ok(false)
    }

    /// Makes the batch's `CLAIMED` rows stale at once; `attempt_id` is not compared.
    async fn release_own(&self, pairs: &[(Key, i32)], _now: Mono) -> Result<u64, StoreError> {
        let keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
        let mut tx = self.begin().await?;
        let done = sqlx::query(RELEASE)
            .bind(self.route)
            .bind(&keys)
            .bind(lease_micros()?)
            .execute(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(done.rows_affected())
    }
}

/// BEGIN on `pool`, then `SET LOCAL lock_timeout = '1s'`. Dropping the txn rolls back. Shared with
/// `super::msg_claim`.
pub(super) async fn begin(pool: &PgPool) -> Result<Transaction<'static, Postgres>, StoreError> {
    let mut tx = pool.begin().await.map_err(store_err)?;
    sqlx::query(LOCK_TIMEOUT)
        .execute(&mut *tx)
        .await
        .map_err(store_err)?;
    Ok(tx)
}

/// [`LEASE`] as `bigint` microseconds.
pub(super) fn lease_micros() -> Result<i64, StoreError> {
    i64::try_from(LEASE.as_micros()).map_err(|_| other(internal("lease overflows bigint")))
}

pub(super) fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

pub(super) fn other(e: Error) -> StoreError {
    StoreError::Other(Box::new(e))
}

/// A pool acquire timeout is `Busy`; anything else is `Other` with [`map`].
pub(super) fn store_err(e: sqlx::Error) -> StoreError {
    match e {
        sqlx::Error::PoolTimedOut => StoreError::Busy,
        e => other(map(e)),
    }
}

/// Maps a sqlx error to a port error as `toolaah-outbox/src/pg/error.rs` does: pool timeout and
/// `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED`, anything else is `INTERNAL`.
pub(super) fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("55P03") => ErrorCode::Busy,
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    match code {
        ErrorCode::Busy => Error::new(code, "database is busy"),
        ErrorCode::RetryExhausted => Error::new(code, "database transaction conflicted"),
        _ => internal("database error"),
    }
}

#[cfg(test)]
mod tests {
    use toolaah_ports::ErrorCode;

    use super::{StoreError, map, store_err};

    #[test]
    fn pool_timeout_is_busy_other_errors_are_internal() {
        assert_eq!(store_err(sqlx::Error::PoolTimedOut), StoreError::Busy);
        match store_err(sqlx::Error::RowNotFound) {
            StoreError::Other(e) => assert_eq!(e.code, ErrorCode::Internal),
            StoreError::Busy => unreachable!("RowNotFound is not busy"),
        }
        assert_eq!(map(sqlx::Error::RowNotFound).detail, "database error");
    }
}
