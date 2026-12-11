#![cfg(feature = "postgres")]
//! U2.00f M16 Postgres stores and `PgDoService` against the `compose.test.yml` `db` profile
//! (`TOOLAAH_TEST_DB_URL`, password via `PGPASSWORD`). Each test gets its own schema with the
//! `contracts/sql` files applied, seeds plain bound rows and drops the schema at the end. With the
//! variable unset every test prints `SKIP pg: TOOLAAH_TEST_DB_URL unset` and returns.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod adapters;
mod approve;
mod cr082;
mod cr086;
mod cr087;
mod cr094;
mod cr095;
mod cr103;
mod facts;
mod harness;
mod service;
mod store;
