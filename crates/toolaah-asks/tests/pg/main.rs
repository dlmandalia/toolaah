#![cfg(feature = "postgres")]
//! CR-068 `PgAskStore` against the `compose.test.yml` `db` profile (`TOOLAAH_TEST_DB_URL`, password
//! via `PGPASSWORD`). Each test gets its own schema with the `contracts/sql` files applied, seeds one
//! `issuer` row and drops the schema at the end. With the variable unset every test prints
//! `SKIP pg: TOOLAAH_TEST_DB_URL unset` and returns. Test names carry the spec item (8a-8j).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); test helpers returning
// it trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod answer;
mod harness;
mod insert;
mod port;
mod series;
