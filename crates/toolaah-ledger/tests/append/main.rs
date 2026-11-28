//! U1.2 M02 append tests (binary `append`). Every test path contains `append`, so
//! `cargo nextest run -p toolaah-ledger -E 'test(/append/)'` selects all of them.
// Test closures return `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod append_chain;
mod append_payload;
mod append_port;
mod fake;
