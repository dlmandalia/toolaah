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
//! CR-132 M35 Postgres store and port type (03-hld-modules §2 M35; sql/0013). Built only with
//! `--features postgres`; not yet wired into core-bin (the M00 CR does that).
//!
//! - [`PgMetricsStore`] is the `MetricsStore` seam on sql/0013 `metric_latency`, `metric_rss` and
//!   `ai_attempt`. Each method runs exactly one INSERT directly on the pool: no explicit
//!   transaction, no retry. Values are bound as given (no stamp unit conversion); `None` is NULL;
//!   `metric_rss.at` is the column default `now()`; `ai_attempt.outcome` is
//!   `attempt_outcome_text`, and an outcome with no text is `INTERNAL` with no statement run.
//! - [`PgMetrics`] is `MetricsRecorder<PgMetricsStore>`, the `Metrics` port over Postgres, built
//!   by [`pg_metrics`].
//!
//! Errors: sqlx errors map as in `toolaah-db` (deadlock and serialization failure are
//! `RETRY_EXHAUSTED`, `lock_timeout` and pool timeout are `BUSY`, the rest is `INTERNAL`,
//! 04-lld/00-error-codes §2). Error details are fixed strings, never the sqlx message, SQL text, a
//! bound value or the connection string.
//!
//! Every statement is a string literal with bound `$n` parameters.

mod error;
mod store;

pub use store::PgMetricsStore;

use sqlx::PgPool;

use crate::metrics::MetricsRecorder;

/// The M35 `Metrics` port over Postgres.
pub type PgMetrics = MetricsRecorder<PgMetricsStore>;

/// The `Metrics` port writing to sql/0013 through `pool`.
pub fn pg_metrics(pool: PgPool) -> PgMetrics {
    MetricsRecorder::new(PgMetricsStore::new(pool))
}
