//! M36 pending-delivery e2e (U3.31; `04-lld/10-delta-v053-api.md`,
//! `10-delta-v053-data.md` §7 and `10-delta-v053-layout.md` v0.5): R7, R8,
//! R15, the actor rules R9-R11b, the PRD v0.55 fixture end to end and 3007,
//! over `GET /v1/reports/pending-delivery` and WA on the fake bridge, against
//! the `compose.test.yml` stack.
//!
//! The stack lock, HTTP client, JSON value and core / bridge clients are the
//! `crate::outbound` ones, the health wait is `crate::stack`, and seed rows
//! go in through `crate::booking_post::db` (`docker compose exec -T
//! toolaah-postgres psql`) where no core route exists. Nothing here skips: a
//! missing stack, route, field or reply is an `Err` and the test fails.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

#[cfg(test)]
mod tests;
