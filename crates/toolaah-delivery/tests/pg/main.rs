#![cfg(feature = "postgres")]
//! U2.00i M18 Postgres tests: `PgHandoverStore` and the `PgDelivery` adapter against a real schema
//! (`compose.test.yml` profile `db`; `TOOLAAH_TEST_DB_URL`). Without the variable each test prints
//! `SKIP db: TOOLAAH_TEST_DB_URL unset` and returns.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod lock;
mod port;
mod release;
mod support;
