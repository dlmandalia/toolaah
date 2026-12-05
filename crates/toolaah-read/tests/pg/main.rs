#![cfg(feature = "postgres")]
//! CR-056 `PgReportStore` / `PgReportTx` against the `compose.test.yml` `db` profile
//! (contracts/sql/0001, 0002, 0003, 0005, 0202, 0209, 0210; `dest_jid` as a fixture). Each test
//! builds a fresh schema and drops it at the end; without `TOOLAAH_TEST_DB_URL` each test prints
//! `SKIP pg` and returns. Seed rows are plain bound-parameter `INSERT`s.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the seam signatures
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod actor;
mod rollback;
mod rows;
mod snapshot;
mod support;
mod timeout;
