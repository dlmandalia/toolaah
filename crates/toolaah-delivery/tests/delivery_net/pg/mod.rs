#![cfg(feature = "postgres")]
//! U2.62 real-database tests: the delivery txn on a fresh schema with every `contracts/sql/*.sql`
//! applied in name order (`compose.test.yml` profile `db`; `TOOLAAH_TEST_DB_URL`, a role that may
//! apply the migrations, i.e. the owner / superuser). Without the variable each test prints
//! `SKIP db: TOOLAAH_TEST_DB_URL unset` and returns.

mod cr063;
mod support;
mod txn;
