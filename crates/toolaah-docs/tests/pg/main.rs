#![cfg(feature = "postgres")]
//! U2.00g M14 Postgres stores against the `compose.test.yml` db profile: `PgStorage`,
//! `PgSeriesStore`, `PgExtraBilledStore`, `PgSeries` and the `DocStore` / `Series` port contracts
//! (04-lld/12-delta-u2-00-split.md). DB tests skip when `TOOLAAH_TEST_DB_URL` is unset.
#![allow(clippy::result_large_err)]

mod support;

mod contracts;
mod extra_billed;
mod race;
mod series;
mod storage;
