#![cfg(feature = "postgres")]
//! CR-132 M35 `PgMetricsStore` and `PgMetrics` against the `compose.test.yml` db profile
//! (sql/0013). Every write is read back column by column. DB tests skip when
//! `TOOLAAH_TEST_DB_URL` is unset.
#![allow(clippy::result_large_err)]

mod support;

mod metrics_pg;
