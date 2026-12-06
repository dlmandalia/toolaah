//! `PgAskStore`: `AskStore` over the pool; one txn per method (see the module doc).

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, Transaction};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{AskId, IssuerId};

use super::error::map;
use crate::open_answer::{AnswerOutcome, AskStore, NewAsk, kind_str};

/// `lock_timeout` 1 s for the current txn (R2-3).
const LOCK_TIMEOUT_SQL: &str = "SET LOCAL lock_timeout = '1s'";

/// Creates the ASK series row of `$1` for the current IST FY (text of `toolaah-delivery`'s
/// `ASK_SERIES_UPSERT_SQL`).
const ASK_SERIES_UPSERT_SQL: &str = "INSERT INTO series (issuer_id, kind, fy, next_no) VALUES ($1, 'ASK', to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY'), 1) ON CONFLICT (issuer_id, kind, fy) DO NOTHING";

/// Locks the ASK series row of `$1` and reads `next_no` (text of `ASK_SERIES_LOCK_SQL`).
const ASK_SERIES_LOCK_SQL: &str = "SELECT next_no FROM series WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY') FOR UPDATE";

/// Moves the locked ASK series row of `$1` on by one (text of `ASK_SERIES_BUMP_SQL`).
const ASK_SERIES_BUMP_SQL: &str = "UPDATE series SET next_no = next_no + 1, version = version + 1, updated_at = now() WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY')";

/// `$1` q_no, `$2` kind, `$3` chat_jid, `$4` payload JSON text, `$5` claim_key.
const ASK_INSERT_SQL: &str = "INSERT INTO ask (q_no, kind, chat_jid, payload, state, claim_key) VALUES ($1, $2, $3, $4::jsonb, 'OPEN', $5) RETURNING id";

/// `$1` id, `$2` answer JSON text, `$3` answered_by (as delivery's `ASK_ANSWER_CAS_SQL`).
const ASK_ANSWER_SQL: &str = "UPDATE ask SET state = 'ANSWERED', answer = $2::jsonb, answered_by = $3, version = version + 1, updated_at = now() WHERE id = $1 AND state = 'OPEN'";

/// Plain read: whether ask `$1` exists.
const ASK_EXISTS_SQL: &str = "SELECT id FROM ask WHERE id = $1";

/// `AskStore` over Postgres.
#[derive(Clone, Debug)]
pub struct PgAskStore {
    pool: PgPool,
    issuer: IssuerId,
}

impl PgAskStore {
    /// A store over `pool`; `issuer` owns the ASK question-number series.
    pub fn new(pool: PgPool, issuer: IssuerId) -> PgAskStore {
        PgAskStore { pool, issuer }
    }

    /// BEGIN READ COMMITTED, then `lock_timeout` 1 s for this txn.
    async fn begin(&self) -> Result<Transaction<'static, Postgres>, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(map)?;
        sqlx::query(LOCK_TIMEOUT_SQL)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(tx)
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

#[async_trait]
impl AskStore for PgAskStore {
    async fn next_q_seq(&self) -> Result<u64, Error> {
        let issuer = self.issuer.get();
        let mut tx = self.begin().await?;
        sqlx::query(ASK_SERIES_UPSERT_SQL)
            .bind(issuer)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        let next: Option<i32> = sqlx::query_scalar(ASK_SERIES_LOCK_SQL)
            .bind(issuer)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        let next = next
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| internal("ASK series has no next number"))?;
        let bumped = sqlx::query(ASK_SERIES_BUMP_SQL)
            .bind(issuer)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        if bumped.rows_affected() != 1 {
            return Err(internal("ASK series row is missing"));
        }
        tx.commit().await.map_err(map)?;
        Ok(next)
    }

    async fn insert_open(&self, ask: NewAsk) -> Result<AskId, Error> {
        let Some(kind) = kind_str(ask.kind) else {
            return Err(Error::new(ErrorCode::Validation, "ask kind is not stored"));
        };
        let mut tx = self.begin().await?;
        let id: i64 = sqlx::query_scalar(ASK_INSERT_SQL)
            .bind(ask.q_no)
            .bind(kind)
            .bind(ask.chat_jid)
            .bind(ask.payload)
            .bind(ask.claim_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)?;
        Ok(AskId::new(id))
    }

    async fn answer_open(
        &self,
        id: AskId,
        answer: &str,
        answered_by: &str,
    ) -> Result<AnswerOutcome, Error> {
        let mut tx = self.begin().await?;
        let updated = sqlx::query(ASK_ANSWER_SQL)
            .bind(id.get())
            .bind(answer)
            .bind(answered_by)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        if updated.rows_affected() == 1 {
            tx.commit().await.map_err(map)?;
            return Ok(AnswerOutcome::Answered);
        }
        tx.rollback().await.map_err(map)?;
        let found: Option<i64> = sqlx::query_scalar(ASK_EXISTS_SQL)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
        Ok(match found {
            Some(_) => AnswerOutcome::NotOpen,
            None => AnswerOutcome::NotFound,
        })
    }
}
