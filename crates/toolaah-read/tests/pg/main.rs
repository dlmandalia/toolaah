#![cfg(feature = "postgres")]
//! CR-056 `PgReportStore` / `PgReportTx` against the `compose.test.yml` `db` profile, the CR-062
//! net terms (`net.rs`; 0216, 0217, 04-lld/12-delta-v061-api.md §7), the CR-121 `PgTradeView`
//! (`trade_view.rs`), the CR-133 `PgReadStore` / `PgStatusStore` read port (`read.rs`) and the
//! CR-153 `PgEventStore` over the `event` ledger (`events.rs`). Each test builds a fresh schema
//! with every `contracts/sql/*.sql` applied and drops it at the end; without `TOOLAAH_TEST_DB_URL`
//! each test prints `SKIP pg` and returns. Seed rows are plain bound-parameter `INSERT`s.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the seam signatures
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod actor;
mod events;
mod net;
mod read;
mod rollback;
mod rows;
mod snapshot;
mod support;
mod timeout;
mod trade_view;
