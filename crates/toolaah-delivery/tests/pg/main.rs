#![cfg(feature = "postgres")]
//! U2.00i M18 Postgres tests: `PgHandoverStore` and the `PgDelivery` adapter against a real schema;
//! CR-069 adds `PgExtraShortStore` and `PgCarrySettleAskHook` (`extra_short`)
//! (`compose.test.yml` profile `db`; `TOOLAAH_TEST_DB_URL`). Without the variable each test prints
//! `SKIP db: TOOLAAH_TEST_DB_URL unset` and returns.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod extra_short;
mod lock;
mod port;
mod release;
mod support;
