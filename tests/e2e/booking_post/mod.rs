//! M36 booking_post e2e (U3.27; `04-lld/08-delta-v042-layout.md` U3.27 row,
//! `04-lld/08-delta-v042-budgets.md` §1/§4, `08-delta-v042-api.md` §1-§2,
//! `08-delta-v042-txn.md`, `08-delta-v042-table.md` §2/§5): FR-142..149,
//! G7 cond 2 (fault suite) and G7-11 (S111 + thumbs-up after post), run
//! against the `compose.test.yml` stack (core, wa-bridge, gowa-stub, Postgres
//! primary + one sync standby, 03-hld-test.md §2) with WA on the fake bridge
//! (`toolaah-gowa-stub`), whose send log is the only send count.
//!
//! Written by the holdout-writer role (ADR-009, ADR-024). Nothing here
//! skips: a missing stack, route, field or service is an `Err` and the test
//! fails. Reuses the U3.25 helpers through `crate::outbound::...` and the
//! same cross-process [`crate::outbound::StackLock`].
//!
//! Row state is read from Postgres with `psql` inside the primary container
//! (`docker compose exec`), SELECT only, against the G4-PASS DDL in
//! `04-lld/08-delta-v042-data.md` §1. No crate dependency is added.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod api;
pub mod db;
pub mod ops;

#[cfg(test)]
mod tests;
