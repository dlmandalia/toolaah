//! `PgMsgClaimStore`: [`ClaimStore`] on `msg_claim` for the WA claims (CR-114; contracts/sql/0011;
//! 04-lld/00-claim-state §1-§3).
//!
//! The rules are `MemStore`'s, with DB time: a claim inserts IN_PROGRESS with `attempt_id = 1`,
//! `attempts = 1` and `lease_until = now() + (62.85 s - elapsed)`, where elapsed is the caller's
//! lease end minus `clock.monotonic()` taken from 62.85 s (sql/0011). Take-over and `fail` match
//! only IN_PROGRESS rows with `lease_until < now()`; take-over adds 1 to `attempt_id` (and to
//! `attempts` when counted) and sets `lease_until = now() + 62.85 s`. `finish` matches IN_PROGRESS
//! with the caller's `attempt_id`; it is one statement through the caller's `Tx` and never commits
//! it, so DONE commits or rolls back with the business write. `release_own` is owner-checked per
//! `(key, attempt_id)`. The `Mono` arguments are never compared: staleness is DB time.
//!
//! Every other operation is one statement in its own txn with `SET LOCAL lock_timeout = '1s'`,
//! committed only on success, so every `Err` writes nothing. Every caller value is a bound
//! parameter. The claim path (`insert_or_read`, `insert_or_read_owned`, `take_over`) waits at most
//! [`CLAIM_ACQUIRE_TIMEOUT`] for its connection and txn, whatever the pool's own acquire timeout is;
//! past it the store is [`StoreError::Busy`] (3004 `BUSY`). The sweep and release paths use the
//! pool's acquire.
//!
//! `result` is `jsonb`: a present result is parsed from its string (a non-JSON string is an error)
//! and read back as `jsonb` text, so replay is JSON-equal, not byte-equal. `msg_claim` has no
//! request hash column: a `Some` hash is `INTERNAL` with no write, and rows read with `None`.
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
use toolaah_ports::{Clock, Mono, Param, StoredResult, Tx};

use super::CLAIM_ACQUIRE_TIMEOUT;
use super::pg::{begin, internal, lease_micros, other, store_err};
use super::store::{ClaimRow, ClaimState, ClaimStore, Key, StoreError};

/// New claim; returns a row only when this call inserted it. `$2` is the lease left in microseconds.
const INSERT: &str = "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
     VALUES ($1, 'IN_PROGRESS', 1, 1, now() + $2 * interval '1 microsecond') \
     ON CONFLICT (key) DO NOTHING RETURNING 1";

/// Columns of one row, with the lease left in microseconds (0 once stale).
macro_rules! columns {
    () => {
        "SELECT key, state, attempt_id, attempts, http_status, result::text, \
         (extract(epoch FROM greatest(interval '0', lease_until - now())) * 1000000)::bigint"
    };
}

/// The row for `$1`.
const READ: &str = concat!(columns!(), " FROM msg_claim WHERE key = $1");

/// IN_PROGRESS rows past their lease, the shape `msg_claim_lease_ix` (sql/0015) serves.
const EXPIRED: &str = concat!(
    columns!(),
    " FROM msg_claim WHERE state = 'IN_PROGRESS' AND lease_until < now() ORDER BY lease_until"
);

/// Take-over CAS; `$2` counts the attempt, `$3` is `LEASE` in microseconds.
const TAKE_OVER: &str = "UPDATE msg_claim SET attempt_id = attempt_id + 1, \
     attempts = attempts + CASE WHEN $2 THEN 1 ELSE 0 END, \
     lease_until = now() + $3 * interval '1 microsecond', updated_at = now() \
     WHERE key = $1 AND state = 'IN_PROGRESS' AND lease_until < now() RETURNING attempt_id";

/// DONE in the caller's txn. `$3`/`$5` say whether `$4`/`$6` hold a value; without one the column is
/// NULL (`Param` has no null).
const DONE: &str = "UPDATE msg_claim SET state = 'DONE', \
     http_status = CASE WHEN $3 THEN $4::int END, \
     result = (CASE WHEN $5 THEN $6 END)::jsonb, updated_at = now() \
     WHERE key = $1 AND state = 'IN_PROGRESS' AND attempt_id = $2";

/// FAILED with the note, only on an IN_PROGRESS row past its lease.
const FAIL: &str = "UPDATE msg_claim SET state = 'FAILED', http_status = $2, \
     result = $3::jsonb, updated_at = now() \
     WHERE key = $1 AND state = 'IN_PROGRESS' AND lease_until < now()";

/// Owner-checked shutdown release (`ClaimStore::release_own`).
const RELEASE: &str = "UPDATE msg_claim m SET lease_until = now() \
     FROM unnest($1::text[], $2::int[]) AS t(k, a) \
     WHERE m.key = t.k AND m.attempt_id = t.a AND m.state = 'IN_PROGRESS'";

/// One row as [`READ`] and [`EXPIRED`] return it.
type Row = (String, String, i32, i32, Option<i32>, Option<String>, i64);

/// [`ClaimStore`] on `msg_claim`, over a lazy pool; `new` does no I/O.
#[derive(Clone)]
pub struct PgMsgClaimStore {
    pool: PgPool,
    clock: Arc<dyn Clock>,
}

impl PgMsgClaimStore {
    /// Store over `pool`; `clock` turns DB lease times into `Mono` deadlines and back.
    pub fn new(pool: PgPool, clock: Arc<dyn Clock>) -> PgMsgClaimStore {
        PgMsgClaimStore { pool, clock }
    }

    /// [`begin`] within [`CLAIM_ACQUIRE_TIMEOUT`], else [`StoreError::Busy`]: the claim path's bound.
    async fn begin_claim(&self) -> Result<Transaction<'static, Postgres>, StoreError> {
        tokio::time::timeout(CLAIM_ACQUIRE_TIMEOUT, begin(&self.pool))
            .await
            .map_err(|_| StoreError::Busy)?
    }

    /// The stored row as a [`ClaimRow`]; `lease_until` is now plus the DB lease left.
    fn to_row(&self, row: Row) -> Result<ClaimRow, StoreError> {
        let (key, state, attempt_id, attempts, status, result, left) = row;
        let key = Key::from(&key).map_err(|_| other(internal("stored claim key is too long")))?;
        let left = Duration::from_micros(u64::try_from(left).unwrap_or(0));
        let lease_until = self
            .clock
            .monotonic()
            .checked_add(left)
            .ok_or_else(|| other(internal("claim lease overflows the clock")))?;
        let state = match state.as_str() {
            "IN_PROGRESS" => ClaimState::InProgress,
            "DONE" => ClaimState::Done,
            "ASKED" => ClaimState::Asked,
            "FAILED" => ClaimState::Failed,
            _ => return Err(other(internal("unknown msg_claim state"))),
        };
        let result = match state {
            ClaimState::InProgress => None,
            _ => {
                let mut r = StoredResult::default();
                r.http_status = status
                    .map(u16::try_from)
                    .transpose()
                    .map_err(|_| other(internal("stored http status is out of range")))?;
                r.result = result;
                Some(r)
            }
        };
        Ok(ClaimRow {
            key,
            state,
            attempt_id,
            attempts,
            lease_until,
            request_hash: None,
            result,
        })
    }
}

/// The lease left from now to `lease_until` on the core clock, floored at 0, as `bigint` microseconds.
fn left_micros(lease_until: Mono, now: Mono) -> Result<i64, StoreError> {
    let left = lease_until.as_duration().saturating_sub(now.as_duration());
    i64::try_from(left.as_micros()).map_err(|_| other(internal("lease overflows bigint")))
}

#[async_trait]
impl ClaimStore for PgMsgClaimStore {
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

    /// `true` when the `INSERT ... ON CONFLICT DO NOTHING RETURNING 1` returned a row. A request
    /// hash is `INTERNAL` with no I/O: `msg_claim` cannot store one.
    async fn insert_or_read_owned(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<(ClaimRow, bool), StoreError> {
        if request_hash.is_some() {
            return Err(other(internal("msg_claim stores no request hash")));
        }
        let left = left_micros(lease_until, self.clock.monotonic())?;
        let mut tx = self.begin_claim().await?;
        let inserted: Option<i32> = sqlx::query_scalar(INSERT)
            .bind(key.as_str())
            .bind(left)
            .fetch_optional(&mut *tx)
            .await
            .map_err(store_err)?;
        let row: Row = sqlx::query_as(READ)
            .bind(key.as_str())
            .fetch_one(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        let mut row = self.to_row(row)?;
        if inserted.is_some() {
            row.lease_until = lease_until;
        }
        Ok((row, inserted.is_some()))
    }

    /// The `Mono` arguments are ignored: staleness and the new lease are DB time.
    async fn take_over(
        &self,
        key: &Key,
        _now: Mono,
        _lease_until: Mono,
        count_attempt: bool,
    ) -> Result<Option<i32>, StoreError> {
        let mut tx = self.begin_claim().await?;
        let attempt_id: Option<i32> = sqlx::query_scalar(TAKE_OVER)
            .bind(key.as_str())
            .bind(count_attempt)
            .bind(lease_micros()?)
            .fetch_optional(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(attempt_id)
    }

    /// One fenced UPDATE through `tx`; never commits or rolls it back.
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &Key,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError> {
        let params = [
            Param::Text(key.as_str().to_owned().into()),
            Param::I64(i64::from(attempt_id)),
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

    /// `now` is ignored: the lease is compared with DB time.
    async fn expired(&self, _now: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        let mut tx = begin(&self.pool).await?;
        let rows: Vec<Row> = sqlx::query_as(EXPIRED)
            .fetch_all(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        rows.into_iter().map(|r| self.to_row(r)).collect()
    }

    /// `now` is ignored: the lease is compared with DB time.
    async fn fail(&self, key: &Key, _now: Mono, note: StoredResult) -> Result<bool, StoreError> {
        let mut tx = begin(&self.pool).await?;
        let done = sqlx::query(FAIL)
            .bind(key.as_str())
            .bind(note.http_status.map(i32::from))
            .bind(note.result.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(done.rows_affected() == 1)
    }

    /// `now` is ignored: the lease is set to DB `now()`.
    async fn release_own(&self, pairs: &[(Key, i32)], _now: Mono) -> Result<u64, StoreError> {
        let keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
        let ids: Vec<i32> = pairs.iter().map(|(_, a)| *a).collect();
        let mut tx = begin(&self.pool).await?;
        let done = sqlx::query(RELEASE)
            .bind(&keys)
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(done.rows_affected())
    }
}
