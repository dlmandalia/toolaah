//! U1.107 M35 metrics recorder: the `Metrics` port over a store seam, plus latency, AI cost and
//! RSS helpers (03-hld-modules §2 M35; 03-hld-nfr NFR-1, NFR-2, NFR-7, NFR-19; sql/0013).
//!
//! # Port to seam
//! `MetricsRecorder<S>` implements `toolaah_ports::Metrics`. Each port call makes exactly one
//! `MetricsStore` call, and each store call is one INSERT (sql/0013):
//! - `latency(row)` -> `insert_latency(&row)` -> `metric_latency`
//! - `rss(process, rss_bytes)` -> `insert_rss(&RssSample { process, rss_bytes })` -> `metric_rss`
//! - `ai_cost(row)` -> `insert_ai_attempt(&row)` -> `ai_attempt`
//!
//! The store's result is returned unchanged (e.g. `QUORUM_LOST`); there is no retry.
//!
//! # Validation
//! Input is checked before the store is called. A failure is `VALIDATION` with one `FieldErr`
//! per bad field (path = the DTO field name, rule `non_empty` or `non_negative`), and **zero**
//! store calls are made, so nothing is written.
//! - `latency`: `path` and `outcome` non-empty; every stamp that is `Some` is `>= 0`.
//! - `rss`: `process` non-empty; `rss_bytes >= 0`.
//! - `ai_cost`: `claim_key`, `provider` and `model` non-empty; `attempt_id`, `ms` and
//!   `queue_ms >= 0`; `tokens` and `cost_paise >= 0` when present. An `AttemptOutcome` with no
//!   contract text (a future variant) is `INTERNAL`, also with zero store calls.
//!
//! # Stamp units
//! Latency stamps are µs (#825 Option 1; sql/0013 "monotonic microsecond stamps"): core writes
//! `Clock::monotonic` µs, and the bridge's t0, t1 and t7 as Unix µs. They are stored exactly as
//! given: no unit conversion and no ordering check across hops. `reply_latency`, `save_latency`,
//! `reallot_latency` and `p95` return results in the input unit (µs). The `LatencyRow` doc in
//! contracts still says ms (evidence/CR-179/defects.md).
//!
//! # RSS thresholds
//! `classify_rss` alarms from `RSS_ALARM_BYTES` (850 MiB, 04-lld/01-budgets-common.md §2) and
//! reports `OverLimit` above `RSS_LIMIT_BYTES` (1 GiB, NFR-19).
//!
//! # RSS reader
//! `process_rss_bytes` reads this process's `VmRSS` from `/proc/self/status` on every call
//! (`parse_vm_rss`: kB to bytes, checked). It is Linux only and `None` elsewhere; there is no
//! cache and no default. `GET /v1/status` serves it as `rss_bytes` (CR-099).
//!
//! # Dead outbox rows
//! `DeadRows` counts the outbox rows that became `DEAD` (`outbox_dead_total`, CR-168) in this
//! process; `DEAD_ROWS` is the one process-wide instance. It is not stored and never goes down.
//!
//! # Stamp book
//! `StampBook` holds the pending points core joins in process before it writes one row (CR-179):
//! t2, t3, t4 per WA msg id, t5 and t6 per WA outbox id, t_commit per (trade, version). It is
//! bounded (120 s, 4,096 entries per map) and has no I/O; `STAMPS` is the one process-wide book.
//! `mono_micros` / `utc_micros` give i64 µs, `None` on overflow.
//!
//! # Deferred
//! Not built here: HDR histograms per path x hop and the 10 s flush (04-lld/01-budgets-edge.md
//! row M35), the RSS sampler, alerts and the monthly cost report.
//!
//! # Postgres
//! The Postgres store is `pg::PgMetricsStore` behind the `postgres` feature, with `pg::PgMetrics`
//! as the port type. core-bin's `wire/read_metrics.rs` sets it as the `Metrics` slot when there is
//! a `PgDb`, and core-bin calls `Metrics::latency` for the WA, UI save and re-allot paths (CR-179).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects
)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod cost;
mod dead;
mod latency;
mod rss;
mod stamps;
mod store;

pub use cost::{CostLine, cost_summary};
pub use dead::{DEAD_ROWS, DeadRows};
pub use latency::{p95, reallot_latency, reply_latency, save_latency};
pub use rss::{
    RSS_ALARM_BYTES, RSS_LIMIT_BYTES, RssLevel, classify_rss, parse_vm_rss, process_rss_bytes,
};
pub use stamps::{
    MsgStamps, ReplyStamps, STAMP_CAP, STAMP_MAX_AGE, STAMPS, StampBook, mono_micros, utc_micros,
};
pub use store::{MetricsStore, RssSample};

use async_trait::async_trait;
use toolaah_ports::{
    AiAttemptRow, AttemptOutcome, Error, ErrorCode, FieldErr, LatencyRow, Metrics,
};

/// The contract text of `o` (paths/extract.yaml `attempts[].outcome`; sql/0013
/// `ai_attempt.outcome`). An unknown future variant is `INTERNAL`.
pub fn attempt_outcome_text(o: AttemptOutcome) -> Result<&'static str, Error> {
    match o {
        AttemptOutcome::Ok => Ok("ok"),
        AttemptOutcome::Timeout => Ok("timeout"),
        AttemptOutcome::Limit => Ok("limit"),
        AttemptOutcome::Error => Ok("error"),
        AttemptOutcome::Invalid => Ok("invalid"),
        AttemptOutcome::Skipped => Ok("skipped"),
        AttemptOutcome::Busy => Ok("busy"),
        AttemptOutcome::Fenced => Ok("fenced"),
        _ => Err(Error::new(
            ErrorCode::Internal,
            "attempt outcome has no contract text",
        )),
    }
}

/// The M35 `Metrics` port: validates each call, then hands one row to `S`.
pub struct MetricsRecorder<S: MetricsStore> {
    store: S,
}

impl<S: MetricsStore> MetricsRecorder<S> {
    /// A recorder writing through `store`.
    pub fn new(store: S) -> Self {
        MetricsRecorder { store }
    }
}

#[async_trait]
impl<S: MetricsStore> Metrics for MetricsRecorder<S> {
    async fn latency(&self, row: LatencyRow) -> Result<(), Error> {
        let mut fields = Vec::new();
        non_empty(&mut fields, "path", &row.path);
        let stamps = [
            ("t0", row.t0),
            ("t1", row.t1),
            ("t2", row.t2),
            ("t3", row.t3),
            ("t4", row.t4),
            ("t5", row.t5),
            ("t6", row.t6),
            ("t7", row.t7),
            ("t_commit", row.t_commit),
            ("t_pickup", row.t_pickup),
            ("t_solve0", row.t_solve0),
            ("t_solve1", row.t_solve1),
            ("t_alloc_commit", row.t_alloc_commit),
            ("t_visible", row.t_visible),
        ];
        for (path, stamp) in stamps {
            if let Some(value) = stamp {
                non_negative(&mut fields, path, value);
            }
        }
        non_empty(&mut fields, "outcome", &row.outcome);
        check(fields, "latency row is invalid")?;
        self.store.insert_latency(&row).await
    }

    async fn rss(&self, process: String, rss_bytes: i64) -> Result<(), Error> {
        let mut fields = Vec::new();
        non_empty(&mut fields, "process", &process);
        non_negative(&mut fields, "rss_bytes", rss_bytes);
        check(fields, "rss sample is invalid")?;
        self.store
            .insert_rss(&RssSample { process, rss_bytes })
            .await
    }

    async fn ai_cost(&self, row: AiAttemptRow) -> Result<(), Error> {
        let mut fields = Vec::new();
        non_empty(&mut fields, "claim_key", &row.claim_key);
        non_negative(&mut fields, "attempt_id", i64::from(row.attempt_id));
        non_empty(&mut fields, "provider", &row.provider);
        non_empty(&mut fields, "model", &row.model);
        non_negative(&mut fields, "ms", i64::from(row.ms));
        non_negative(&mut fields, "queue_ms", i64::from(row.queue_ms));
        if let Some(tokens) = row.tokens {
            non_negative(&mut fields, "tokens", i64::from(tokens));
        }
        if let Some(cost) = row.cost_paise {
            non_negative(&mut fields, "cost_paise", cost.paise());
        }
        check(fields, "ai attempt row is invalid")?;
        attempt_outcome_text(row.outcome)?;
        self.store.insert_ai_attempt(&row).await
    }
}

fn non_empty(fields: &mut Vec<FieldErr>, path: &'static str, value: &str) {
    if value.is_empty() {
        fields.push(FieldErr::new(path, "non_empty"));
    }
}

fn non_negative(fields: &mut Vec<FieldErr>, path: &'static str, value: i64) {
    if value < 0 {
        fields.push(FieldErr::new(path, "non_negative"));
    }
}

/// `VALIDATION` listing `fields`, or `Ok` when there are none.
fn check(fields: Vec<FieldErr>, detail: &'static str) -> Result<(), Error> {
    if fields.is_empty() {
        return Ok(());
    }
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.extend(fields);
    Err(err)
}
