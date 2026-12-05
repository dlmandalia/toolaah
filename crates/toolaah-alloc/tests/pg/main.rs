#![cfg(feature = "postgres")]
//! U2.00d M12 Postgres stores and `PgAllocService` against the `compose.test.yml` `db` stack. Each
//! test runs in its own schema loaded from `contracts/sql`, and prints
//! `SKIP pg: TOOLAAH_TEST_DB_URL unset` and passes when the variable is unset.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); allowed in tests (ports README).
#![allow(clippy::result_large_err)]

mod commit;
mod future_gate;
mod path_b;
mod reallot;
mod service;
mod support;
