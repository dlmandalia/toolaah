//! U1.67 M27 mirror tests (binary `mirror`). Every test name contains `mirror`, so
//! `cargo nextest run -p toolaah-sheet -E 'test(/mirror/)'` selects all of them.
// Test closures return `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod fake;
mod mirror_access;
mod mirror_errors;
mod mirror_payload;
mod mirror_port;
mod mirror_push;
