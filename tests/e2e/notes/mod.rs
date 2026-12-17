//! M36 notes e2e (U3.22): SC-15 future sale and peti (FR-124, FR-125),
//! SC-16 qty-cut settlement (FR-126), SC-17 LKS Delivery post (FR-128) and
//! the FR-72 premium reminder (`fr72.rs`, CR-169), driven over HTTP against
//! the `compose.test.yml` stack.
//!
//! Sources: `07a-test-plan-annex.md` §1 (AT pass text) and §2 (GC-16,
//! GC-17); `04-lld/05-delta-v027-notes.md` §2 (routes) and §3 (money);
//! `03-hld-delta-v027.md` §2; `03-hld-test.md` §2 (stack) and §4 (fake
//! clock); `02-prd-channels` FR-72, the `07-test-plan.md` FR-72 row and
//! CR-168 (reminder by N + 1 min, failed sends retried). Sends are counted
//! on the fake WA bridge (`toolaah-gowa-stub`, `GET /test/sends`); time
//! comes only from `POST /v1/test/clock`.
//!
//! The FR-72 ATs set `trade.created_at` of their own trades to the core
//! fake now by psql (it is DB real time, and the reminder waits from it),
//! advance core and bridge together in 20 s steps (`Clock::advance`), and
//! read N from Settings `reminder.premium_min`. AT (b) stops and restarts
//! `toolaah-gowa-stub` (test stack only) through the `booking_post::ops::
//! Restore` guard, so the stub is started again even when the AT fails.
//!
//! The twelve ATs are `#[ignore]`d so `cargo test --workspace` needs no stack.
//! Live run, from the repo root on Linux and Windows alike:
//!
//! ```text
//! bash deploy/images/test/build.sh
//! docker compose -f compose.test.yml --profile full up -d --wait
//! cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture
//! docker compose -f compose.test.yml --profile full down -v
//! ```
//!
//! The suite seeds its own master rows and settings: before the first core
//! call, `Ctx::start` runs the seed step once per process, through `docker
//! compose exec -T toolaah-postgres psql` on the primary (CR-151, CR-167):
//! `notes/seed.sql` (one legal entity, one issuer for the Q series), then
//! `notes/default_issuer.sql` (Settings `default_issuer` = the lowest issuer
//! id, only when no such setting exists). When that adds the setting, the
//! step restarts `toolaah-core`, `toolaah-wa-bridge` and `toolaah-ai-adapter`
//! in that order (`restart` then `up -d --wait --no-deps`) and waits for each
//! to be healthy, because core reads `default_issuer` only when it wires up.
//! When the setting is already there nothing restarts. No manual setting is
//! needed. A seed or restart failure fails the AT.
//!
//! Each `Ctx::start` drains the stub before it resets it: it polls
//! `GET /test/sends` until the count and highest `seq` are unchanged for
//! `QUIET_POLLS` polls in a row, at most `POLL_ATTEMPTS` polls, else it
//! fails. So a send an earlier AT left in flight cannot land in the next
//! AT's window (CR-165 defects row 5). AT-FR-126-d also waits for its own
//! LKS Delivery post before it ends.
//!
//! In a live run nothing skips: an unreachable stack, a failed seed, a
//! missing route or a missing field is an `Err` and the test fails. Known
//! gaps in the stack and the code under test are listed in
//! `evidence/U3.22/defects.md`, `evidence/CR-151/defects.md`,
//! `evidence/CR-167/defects.md` and `evidence/CR-169/defects.md`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

pub mod api;
pub mod fixture;
pub mod http;
pub mod json;

#[cfg(test)]
mod fixture_tests;
#[cfg(test)]
mod fr72;
#[cfg(test)]
mod sc15;
#[cfg(test)]
mod sc16;
#[cfg(test)]
mod sc17;
#[cfg(test)]
mod tests;
