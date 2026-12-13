#![cfg(feature = "postgres")]
//! CR-130 M19 `PgDayStore`, `PgNightlyStore` and `ReconService::with_pg` against the
//! `compose.test.yml` `db` profile (`TOOLAAH_TEST_DB_URL`, password via `PGPASSWORD`). Each test
//! gets its own schema with the `contracts/sql` files applied, seeds plain bound rows and drops the
//! schema at the end. With the variable unset every test prints `SKIP pg: TOOLAAH_TEST_DB_URL
//! unset` and returns (it panics under `TOOLAAH_REQUIRE_PG=1`).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod day;
mod harness;
mod nightly;
mod port;
