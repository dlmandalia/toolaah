//! M36 golden WA replay harness (U2.22, 04-lld/02-w2-ops.md §6).
//!
//! Posts each golden case (`tests/golden/booking/`, U2.21) to the
//! `toolaah-gowa-stub` webhook, advances the fake clock on core and bridge
//! through `POST /v1/test/clock`, then asserts the stub-recorded sends, the
//! DB rows, zero writes where a case expects none, and records t0..t7 per
//! message.
//!
//! The submodules are the shared replay helpers the Lakshmana ruling of
//! 27-11 21:20 moved here from the closed #123 (`tests/e2e/harness/**`
//! stays holdout-only): stack addresses ([`addrs`]), a std-only HTTP client
//! ([`http`]), the stub client ([`stub`]), clock control ([`clock`]), DB
//! assertions ([`db`]), the per-message timing record ([`timing`]), the
//! golden corpus loader ([`corpus`]), a cross-process stack lock ([`lock`])
//! and the runner itself ([`runner`]). U3.01 and U3.02a reuse them.
//!
//! Written by the holdout-writer role. Nothing here skips: if the stack,
//! the corpus or the DB is missing, the caller gets an `Err` and the tests
//! fail.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod addrs;
pub mod clock;
pub mod corpus;
pub mod db;
pub mod http;
pub mod lock;
pub mod runner;
pub mod stub;
pub mod timing;

#[cfg(test)]
mod tests;
