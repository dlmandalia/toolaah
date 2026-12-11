//! M36 shared latency harness (U3.02a; 04-lld/03-w3.md §3, 03-hld-wa-path
//! §2, 04-lld/00-bench-hooks.md §2).
//!
//! Pure data and arithmetic: no clock is read, nothing is written, no
//! process is spawned. Callers pass monotonic microsecond stamps (sql/0013
//! `metric_latency`: "clock columns are monotonic microsecond stamps").
//! The same pieces serve the code/file suites here, the AI and UI suites
//! (U3.02b/c) and the replay and UI flows (the helpers #123 planned under
//! `tests/e2e/harness/**`, moved here by the 27-11 21:20 ruling).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod gate;
pub mod hops;
pub mod path;
pub mod recorder;
pub mod sample;
pub mod stats;
pub mod summary;

pub use gate::{Gate, GateFailure, GateReport, evaluate_latencies, gate_for};
pub use hops::{CLOUD_HOP_BUDGET_MS, CODE_HOP_BUDGET_MS, HOP_NAMES, HOPS, HopHistograms};
pub use path::LatencyPath;
pub use recorder::Recorder;
pub use sample::{POINTS, Sample, SampleError};
pub use stats::{Histogram, MIN_N_P95, MIN_N_P99, ms_ceil, nearest_rank};
pub use summary::{Summary, check_summary};

#[cfg(test)]
mod tests;
