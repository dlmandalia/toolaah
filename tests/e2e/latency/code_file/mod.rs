//! U3.02a code-path and file-path latency suites (04-lld/03-w3.md §3:
//! n >= 200, p50/p95; code p95 6 s, hop budget 2,550 ms; file p95 15 s).
//!
//! A suite drives a [`driver::PathDriver`] n times per path and gates the
//! result with the shared harness. This unit ships [`sample_timings`], a
//! deterministic driver with timings defined here (ADR-024 ruling); the
//! real-clock driver for the PC stack and `evidence/U3.02a/` come with the
//! real run.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod driver;
pub mod sample_timings;
pub mod suite;

#[cfg(test)]
mod tests;
