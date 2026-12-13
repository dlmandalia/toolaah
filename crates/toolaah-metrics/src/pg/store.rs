//! `MetricsStore` on Postgres (sql/0013 `metric_latency`, `metric_rss`, `ai_attempt`).

use std::future::Future;

use sqlx::PgPool;
use toolaah_ports::{AiAttemptRow, Error, LatencyRow};

use super::error::map;
use crate::metrics::{MetricsStore, RssSample, attempt_outcome_text};

const INSERT_LATENCY: &str = "insert into metric_latency \
     (path, t0, t1, t2, t3, t4, t5, t6, t7, t_commit, t_pickup, t_solve0, t_solve1, \
     t_alloc_commit, t_visible, outcome) \
     values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)";
const INSERT_RSS: &str = "insert into metric_rss (process, rss_bytes) values ($1, $2)";
const INSERT_AI_ATTEMPT: &str = "insert into ai_attempt \
     (claim_key, attempt_id, provider, model, outcome, ms, queue_ms, tokens, cost_paise) \
     values ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// `MetricsStore` over a pool; every method is one INSERT on the pool.
#[derive(Clone)]
pub struct PgMetricsStore {
    pool: PgPool,
}

impl PgMetricsStore {
    /// Wraps the write pool.
    pub fn new(pool: PgPool) -> PgMetricsStore {
        PgMetricsStore { pool }
    }

    async fn latency(&self, row: &LatencyRow) -> Result<(), Error> {
        sqlx::query(INSERT_LATENCY)
            .bind(row.path.as_str())
            .bind(row.t0)
            .bind(row.t1)
            .bind(row.t2)
            .bind(row.t3)
            .bind(row.t4)
            .bind(row.t5)
            .bind(row.t6)
            .bind(row.t7)
            .bind(row.t_commit)
            .bind(row.t_pickup)
            .bind(row.t_solve0)
            .bind(row.t_solve1)
            .bind(row.t_alloc_commit)
            .bind(row.t_visible)
            .bind(row.outcome.as_str())
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }

    async fn rss(&self, sample: &RssSample) -> Result<(), Error> {
        sqlx::query(INSERT_RSS)
            .bind(sample.process.as_str())
            .bind(sample.rss_bytes)
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }

    async fn ai_attempt(&self, row: &AiAttemptRow) -> Result<(), Error> {
        let outcome = attempt_outcome_text(row.outcome)?;
        sqlx::query(INSERT_AI_ATTEMPT)
            .bind(row.claim_key.as_str())
            .bind(row.attempt_id)
            .bind(row.provider.as_str())
            .bind(row.model.as_str())
            .bind(outcome)
            .bind(row.ms)
            .bind(row.queue_ms)
            .bind(row.tokens)
            .bind(row.cost_paise.map(|c| c.paise()))
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }
}

impl MetricsStore for PgMetricsStore {
    fn insert_latency(&self, row: &LatencyRow) -> impl Future<Output = Result<(), Error>> + Send {
        self.latency(row)
    }

    fn insert_rss(&self, sample: &RssSample) -> impl Future<Output = Result<(), Error>> + Send {
        self.rss(sample)
    }

    fn insert_ai_attempt(
        &self,
        row: &AiAttemptRow,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        self.ai_attempt(row)
    }
}
