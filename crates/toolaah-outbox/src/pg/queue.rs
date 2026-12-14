//! `PgOutboxStore`: `OutboxStore` on the `outbox` table (queue/store.rs; contracts/sql/0012_outbox.sql,
//! 0203_outbox_gate.sql). Behaviour matches `queue::MemStore`.

use std::time::Duration;

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, Transaction};
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Param, Tx};
use toolaah_types::OutboxId;

use super::error::{internal, map, micros, not_found, validation};
use crate::queue::{ClaimedRow, OutboxStore};

/// 0012: outbox statements use `lock_timeout = 1 s`.
const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '1s'";

/// Producers leave `dest_class`, `party_id` and `gate_version` NULL (0203).
const INSERT: &str = "INSERT INTO outbox (kind, payload, due_at) \
     VALUES ($1, $2::jsonb, now() + $3 * interval '1 microsecond') RETURNING id";

/// Claimable rows (due `NEW`, or `CLAIMED` with an expired lease) that `outbox_v4_gated_claim` would
/// accept as `CLAIMED`, oldest `due_at` first, ties by id, skipping rows locked elsewhere. `$3` is
/// the store's kind set as a bound `text[]` (NULL for an unscoped store); the kind filter sits in
/// `picked`'s `WHERE`, so other kinds' rows are never locked, changed or counted against `$1`.
const CLAIM: &str = "WITH picked AS (\
     SELECT id FROM outbox \
     WHERE ((state = 'NEW' AND due_at <= now()) OR (state = 'CLAIMED' AND claim_until <= now())) \
     AND (dest_class IS NULL OR dest_class IN ('lks_group', 'internal') OR gate_version IS NOT NULL) \
     AND ($3::text[] IS NULL OR kind = ANY($3::text[])) \
     ORDER BY due_at, id LIMIT $1 FOR UPDATE SKIP LOCKED) \
     UPDATE outbox o SET state = 'CLAIMED', claim_until = now() + $2 * interval '1 microsecond' \
     FROM picked WHERE o.id = picked.id \
     RETURNING o.id, o.kind, o.payload::text, o.attempts, \
     (extract(epoch FROM o.due_at) * 1000000)::bigint";

/// Moves an open row to `DONE`; a row in any other state is left as is.
const DONE: &str = "UPDATE outbox SET state = 'DONE', claim_until = NULL \
     WHERE id = $1 AND state IN ('NEW', 'CLAIMED')";

const EXISTS: &str = "SELECT id FROM outbox WHERE id = $1";

/// `DONE` for a row whose kind is in `$2` (a bound `text[]`); a row of any other kind is never
/// changed.
const DONE_KINDS: &str = "UPDATE outbox SET state = 'DONE', claim_until = NULL \
     WHERE id = $1 AND state IN ('NEW', 'CLAIMED') AND kind = ANY($2::text[])";

/// `EXISTS` filtered by kind as in `DONE_KINDS`, so a row of another kind is `NOT_FOUND`.
const EXISTS_KINDS: &str = "SELECT id FROM outbox WHERE id = $1 AND kind = ANY($2::text[])";

const LOCK_ROW: &str = "SELECT state, attempts FROM outbox WHERE id = $1 FOR UPDATE";

const DEAD: &str =
    "UPDATE outbox SET state = 'DEAD', attempts = $2, claim_until = NULL WHERE id = $1";

const RETRY: &str = "UPDATE outbox SET state = 'NEW', attempts = $2, \
     due_at = now() + $3 * interval '1 microsecond', claim_until = NULL WHERE id = $1";

/// Earliest future `NEW` `due_at`; `$1` is the kind set as in `CLAIM` (NULL: every kind).
const NEXT_DUE: &str = "SELECT (extract(epoch FROM min(due_at)) * 1000000)::bigint \
     FROM outbox WHERE state = 'NEW' AND due_at > now() \
     AND ($1::text[] IS NULL OR kind = ANY($1::text[]))";

/// The ten `outbox.kind` strings of 0012 as `&'static str`; any other stored value is `INTERNAL`.
fn kind(stored: &str) -> Result<&'static str, Error> {
    Ok(match stored {
        "wa_reply" => "wa_reply",
        "wa_react" => "wa_react",
        "wa_file" => "wa_file",
        "holding" => "holding",
        "render" => "render",
        "reallot" => "reallot",
        "vault_deliver" => "vault_deliver",
        "sheet_mirror" => "sheet_mirror",
        "digest" => "digest",
        "reminder" => "reminder",
        _ => return Err(internal("unknown outbox kind")),
    })
}

fn attempts(stored: i32) -> Result<u32, Error> {
    u32::try_from(stored).map_err(|_| internal("negative outbox attempts"))
}

/// `OutboxStore` (queue/store.rs) on Postgres over the `PgDb::outbox()` pool. `insert` and
/// `mark_done` run in the caller's `Tx`; `claim`, `complete`, `fail` and `next_due` each run in their
/// own txn with `lock_timeout` 1 s (0012) and lock only `outbox`.
///
/// An unscoped store (`new`) claims and wakes for every kind. A scoped store (`for_kinds`) claims
/// and wakes only for its kinds: `claim` and `next_due` bind the set as one `text[]` and filter in
/// SQL. `insert`, `complete`, `fail` and `mark_done` ignore the store's kinds. `complete_kinds` is
/// the kind-filtered complete: it binds the caller's kind set the same way, in its own txn.
#[derive(Clone, Debug)]
pub struct PgOutboxStore {
    pool: PgPool,
    /// `None`: unscoped.
    kinds: Option<Vec<&'static str>>,
}

impl PgOutboxStore {
    /// Unscoped store over `pool`, the pool `PgDb::outbox()` returns: claims every kind.
    pub fn new(pool: PgPool) -> PgOutboxStore {
        PgOutboxStore { pool, kinds: None }
    }

    /// Store over `pool` that claims and wakes only for `kinds`, each one of the ten 0012 kinds;
    /// duplicates have no effect. An empty set or any other string is `VALIDATION` on `kinds`.
    pub fn for_kinds(pool: PgPool, kinds: &[&str]) -> Result<PgOutboxStore, Error> {
        let refuse = || validation("kinds", "kinds must be a non-empty set of outbox kinds");
        if kinds.is_empty() {
            return Err(refuse());
        }
        let kinds = kinds
            .iter()
            .map(|k| kind(k).map_err(|_| refuse()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PgOutboxStore {
            pool,
            kinds: Some(kinds),
        })
    }

    /// BEGIN on the pool, then `SET LOCAL lock_timeout = '1s'`. Dropping the txn rolls back.
    async fn begin(&self) -> Result<Transaction<'static, Postgres>, Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query(LOCK_TIMEOUT)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(tx)
    }
}

#[async_trait]
impl OutboxStore for PgOutboxStore {
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: &'static str,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error> {
        let delay = micros(delay)?;
        let params = [
            Param::Text(kind.into()),
            Param::Text(payload.into()),
            Param::I64(delay),
        ];
        let id = tx
            .fetch_i64(INSERT, &params)
            .await?
            .ok_or_else(|| internal("outbox insert returned no id"))?;
        Ok(OutboxId::new(id))
    }

    async fn claim(
        &self,
        limit: usize,
        lease: Duration,
        out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error> {
        let lease = micros(lease)?;
        if limit == 0 {
            return Ok(());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut tx = self.begin().await?;
        let rows: Vec<(i64, String, String, i32, i64)> = sqlx::query_as(CLAIM)
            .bind(limit)
            .bind(lease)
            .bind(&self.kinds)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
        let mut claimed = Vec::with_capacity(rows.len());
        for (id, stored_kind, payload, tries, due_at) in rows {
            claimed.push((
                due_at,
                ClaimedRow {
                    id: OutboxId::new(id),
                    kind: kind(&stored_kind)?,
                    payload,
                    attempts: attempts(tries)?,
                },
            ));
        }
        tx.commit().await.map_err(map)?;
        // RETURNING has no order; hand rows out by `due_at, id`.
        claimed.sort_unstable_by_key(|(due_at, row)| (*due_at, row.id));
        out.extend(claimed.into_iter().map(|(_, row)| row));
        Ok(())
    }

    async fn complete(&self, id: OutboxId) -> Result<(), Error> {
        let mut tx = self.begin().await?;
        let done = sqlx::query(DONE)
            .bind(id.get())
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        if done.rows_affected() == 0 {
            let found: Option<i64> = sqlx::query_scalar(EXISTS)
                .bind(id.get())
                .fetch_optional(&mut *tx)
                .await
                .map_err(map)?;
            found.ok_or_else(not_found)?;
        }
        tx.commit().await.map_err(map)
    }

    async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error> {
        let mut tx = self.begin().await?;
        let done = sqlx::query(DONE_KINDS)
            .bind(id.get())
            .bind(kinds)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        if done.rows_affected() == 0 {
            let found: Option<i64> = sqlx::query_scalar(EXISTS_KINDS)
                .bind(id.get())
                .bind(kinds)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map)?;
            found.ok_or_else(not_found)?;
        }
        tx.commit().await.map_err(map)
    }

    async fn fail(
        &self,
        id: OutboxId,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<(), Error> {
        let mut tx = self.begin().await?;
        let (state, tries): (String, i32) = sqlx::query_as(LOCK_ROW)
            .bind(id.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?
            .ok_or_else(not_found)?;
        if !matches!(state.as_str(), "NEW" | "CLAIMED") {
            return Ok(());
        }
        let n = attempts(tries)?
            .checked_add(1)
            .ok_or_else(|| internal("outbox attempts overflow"))?;
        let stored_n = i32::try_from(n).map_err(|_| internal("outbox attempts overflow"))?;
        let q = match retry(n) {
            None => sqlx::query(DEAD).bind(id.get()).bind(stored_n),
            Some(wait) => sqlx::query(RETRY)
                .bind(id.get())
                .bind(stored_n)
                .bind(micros(wait)?),
        };
        q.execute(&mut *tx).await.map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn mark_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error> {
        let params = [Param::I64(id.get())];
        if tx.execute(DONE, &params).await? == 0 {
            // Nothing changed: the row is already final, or unknown.
            tx.fetch_i64(EXISTS, &params).await?.ok_or_else(not_found)?;
        }
        Ok(())
    }

    async fn next_due(&self) -> Result<Option<UtcTime>, Error> {
        let mut tx = self.begin().await?;
        let due: Option<i64> = sqlx::query_scalar(NEXT_DUE)
            .bind(&self.kinds)
            .fetch_one(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)?;
        Ok(due.map(UtcTime::from_unix_micros))
    }
}
