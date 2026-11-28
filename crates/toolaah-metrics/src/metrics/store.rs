//! Storage seam for `MetricsRecorder`: one INSERT per port call (sql/0013).

use std::future::Future;

use toolaah_ports::{AiAttemptRow, Error, LatencyRow};

/// One `metric_rss` row; `at` is the column default `now()` (sql/0013 `metric_rss`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RssSample {
    /// `process`, e.g. `core`.
    pub process: String,
    /// `rss_bytes`, never negative.
    pub rss_bytes: i64,
}

/// The three statements `MetricsRecorder` issues. Each method maps to exactly one INSERT
/// (sql/0013): `insert_latency` into `metric_latency`, `insert_rss` into `metric_rss` and
/// `insert_ai_attempt` into `ai_attempt`. An implementation returns typed errors
/// (04-lld/00-error-codes), e.g. `QUORUM_LOST`, and never retries.
pub trait MetricsStore: Send + Sync {
    /// One `INSERT INTO metric_latency`, the row as given.
    fn insert_latency(&self, row: &LatencyRow) -> impl Future<Output = Result<(), Error>> + Send;
    /// One `INSERT INTO metric_rss (process, rss_bytes)`.
    fn insert_rss(&self, sample: &RssSample) -> impl Future<Output = Result<(), Error>> + Send;
    /// One `INSERT INTO ai_attempt`, the row as given.
    fn insert_ai_attempt(
        &self,
        row: &AiAttemptRow,
    ) -> impl Future<Output = Result<(), Error>> + Send;
}
