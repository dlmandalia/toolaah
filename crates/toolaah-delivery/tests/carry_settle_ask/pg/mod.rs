#![cfg(feature = "postgres")]
//! U2.56 real-database tests: the WA carry pick's `msg_claim` fence on a fresh schema with every
//! `contracts/sql/*.sql` applied in name order (`compose.test.yml` profile `db`;
//! `TOOLAAH_TEST_DB_URL`, a role that may apply the migrations, i.e. the owner / superuser). Without
//! the variable each test prints `SKIP db: TOOLAAH_TEST_DB_URL unset` and returns.

mod fence;
mod support;
