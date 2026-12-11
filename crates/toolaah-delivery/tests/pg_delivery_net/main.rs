#![cfg(feature = "postgres")]
//! CR-076 real-database tests: `PgDelivery::handover` through `Arc<dyn DeliveryService>`, with the
//! delivery-net flag off (the v053 path) and on (`DeliveryNet::deliver`, 12-delta-v061-txn.md §3),
//! on a fresh schema with every `contracts/sql/*.sql` applied in name order (`compose.test.yml`
//! profile `db`; `TOOLAAH_TEST_DB_URL`, the migration owner role). Without the variable each test
//! prints `SKIP db: TOOLAAH_TEST_DB_URL unset` and returns. Every test name starts with
//! `pg_delivery_net_`. Allocations get their `do_id` from the seed: nothing on main stamps it before
//! a handover.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod errors;
mod off;
mod on;
mod order;
mod refusals;
mod support;
