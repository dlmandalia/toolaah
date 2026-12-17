//! U3.02a code-path and file-path latency suites (04-lld/03-w3.md §3:
//! n >= 200, p50/p95; code p95 6 s, hop budget 2,550 ms; file p95 15 s).
//!
//! A suite drives a [`driver::PathDriver`] n times per path and gates the
//! result with the shared harness. Two drivers exist:
//!
//! - [`sample_timings::SampleTimings`]: deterministic timings defined here
//!   (ADR-024 ruling). `at_nfr_1_a` and the suite tests run on it under a
//!   plain `cargo test`.
//! - [`real_clock::RealClockDriver`] (CR-172): the PC stack on the real
//!   clock. Each sample posts one fresh code-path inbound (golden GC-01d,
//!   price stepped per sample) to the stack's allowlisted LKS Bullion group
//!   (`fr60_bullion_jid`) through `toolaah-gowa-stub`; t0 is the stub's
//!   webhook `t0` and t7 the
//!   `received_at` of the first send that targets that message and is not
//!   the 👀 reaction. t1..t6 stay unset and no fake clock is touched. The
//!   file path is `Unsupported(File)` until the bridge and WA flow carry a
//!   `media_ref` (`evidence/CR-172/defects.md`). Its self-tests
//!   (`real_clock_tests.rs`) use an in-memory stub and need no stack.
//!
//! The live test `live::at_nfr_1_a_real_clock` is `#[ignore]`d. It takes
//! the stack lock, runs n = `SAMPLE_N` per path (code first), prints n,
//! incomplete, wrong-path, p50/p95/p99 and max per path, and fails on
//! `Unsupported` or a failed gate. Only when both paths ran does it write
//! the summary, to the file named by `U302A_SUMMARY_OUT`, with the commit
//! from `U302A_COMMIT` and the comma-separated image digests from
//! `U302A_IMAGE_DIGESTS`; it never writes into `evidence/U3.02a/` itself.
//! Live run, from the repo root on Linux and Windows alike:
//!
//! ```text
//! bash tests/stack-secrets.sh
//! bash deploy/images/test/build.sh
//! docker compose -f compose.test.yml --profile full up -d --wait
//! U302A_COMMIT=<sha> U302A_IMAGE_DIGESTS=<a,b,..> U302A_SUMMARY_OUT=<file> \
//!   cargo test -p toolaah-e2e code_file::live -- --ignored --nocapture
//! docker compose -f compose.test.yml --profile full down -v
//! ```
//!
//! `evidence/CR-172/run.sh` does this on a scratch compose project. The
//! U3.02a evidence (`evidence/U3.02a/{linux.log,windows.log,summary.json}`)
//! comes only from the operator's real run on both OSes.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod driver;
#[cfg(test)]
mod live;
pub mod real_clock;
pub mod sample_timings;
pub mod suite;

#[cfg(test)]
mod real_clock_tests;
#[cfg(test)]
mod tests;
