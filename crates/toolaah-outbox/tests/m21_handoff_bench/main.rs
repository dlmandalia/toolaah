#![cfg(feature = "pg-tests")]
//! CR-194 (D-674, G7 M-4) M21 handoff p99 benches and the C-N1 / U0.13 real-DB lock-order test on
//! PostgreSQL 16 (04-lld/06-delta-v032-budgets.md §1-§3; 04-lld/06-delta-v032-txn.md; contracts/sql/
//! lock_order.txt, 0020). Each test creates its own database `toolaah_cr194_*` from the URL in
//! `TOOLAAH_TEST_PG_URL` (else `TOOLAAH_TEST_DB_URL`), applies every `contracts/sql/*.sql` in
//! filename order as that (owner) role, runs every measured and asserted statement on
//! `toolaah_app` pools, then drops it with `DROP DATABASE … WITH (FORCE)`. The target builds only
//! with `--features pg-tests`, and every test is `#[ignore]`, so `factory/checks.sh` runs none of
//! them; with `--include-ignored` a missing variable or server fails every test (no skip). Timed
//! handoffs are the FR-118 DO pack (gate only): `party_send_switch` FOR SHARE fails `42501` as
//! `toolaah_app` (evidence/CR-072/defects.md D2). See README.md.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on helpers returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod bench;
mod harness;
mod lock_order;
mod stack;
