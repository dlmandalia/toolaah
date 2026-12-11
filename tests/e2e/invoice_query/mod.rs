//! M36 invoice supersede + query escalate e2e (U3.29; `04-lld/09-delta-v048-
//! {layout,table,api,txn,data,budgets}.md`): FR-150..156 and G7 conditions
//! 2, 4 and 8 (table §5), run against the `compose.test.yml` stack with WA
//! on the fake bridge (`toolaah-gowa-stub`), whose send log is the only
//! send count.
//!
//! Written by the holdout-writer role (ADR-009, ADR-024). Nothing here
//! skips: a missing stack, route, field or service is an `Err` and the test
//! fails. The shared HTTP client, JSON value, core/stub clients and the
//! cross-process stack lock come from `crate::outbound` (U3.25); this module
//! adds only the v0.48 invoice / escalate / bridge clients and the docker
//! fault guards.
//!
//! Stack tests are `#[ignore]`d under a plain `cargo test`. Run them with
//! the stack up: `docker compose -f compose.test.yml up -d --wait`, then
//! `cargo test -p toolaah-e2e invoice_query:: -- --ignored`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod api;
pub mod faults;

#[cfg(test)]
mod tests;
