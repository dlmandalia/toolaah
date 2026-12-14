//! M36 notes e2e (U3.22): SC-15 future sale and peti (FR-124, FR-125),
//! SC-16 qty-cut settlement (FR-126) and SC-17 LKS Delivery post (FR-128),
//! driven over HTTP against the `compose.test.yml` stack.
//!
//! Sources: `07a-test-plan-annex.md` §1 (AT pass text) and §2 (GC-16,
//! GC-17); `04-lld/05-delta-v027-notes.md` §2 (routes) and §3 (money);
//! `03-hld-delta-v027.md` §2; `03-hld-test.md` §2 (stack) and §4 (fake
//! clock). Sends are counted on the fake WA bridge (`toolaah-gowa-stub`,
//! `GET /test/sends`); time comes only from `POST /v1/test/clock`.
//!
//! The ten ATs are `#[ignore]`d so `cargo test --workspace` needs no stack.
//! Live run, from the repo root on Linux and Windows alike:
//!
//! ```text
//! bash deploy/images/test/build.sh
//! docker compose -f compose.test.yml --profile full up -d --wait
//! cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture
//! docker compose -f compose.test.yml --profile full down -v
//! ```
//!
//! The suite seeds its own master rows: before the first core call,
//! `Ctx::start` applies `notes/seed.sql` (one legal entity, one issuer for
//! the Q series) to the primary through `docker compose exec -T
//! toolaah-postgres psql`, once per process. A seed failure fails the AT.
//!
//! In a live run nothing skips: an unreachable stack, a failed seed, a
//! missing route or a missing field is an `Err` and the test fails. Known
//! gaps in the stack and the code under test are listed in
//! `evidence/U3.22/defects.md` and `evidence/CR-151/defects.md`.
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
mod sc15;
#[cfg(test)]
mod sc16;
#[cfg(test)]
mod sc17;
#[cfg(test)]
mod tests;
