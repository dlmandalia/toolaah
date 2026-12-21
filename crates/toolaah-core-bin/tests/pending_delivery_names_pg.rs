#![cfg(feature = "postgres")]
//! CR-203 (D-683) `wire::wa::PgReportNames` against the `compose.test.yml` `db` profile: the
//! party `display_name` and the commodity `name` with `base_unit` as the unit code, read on a
//! pool; a missing row is `Err`. Each test builds a fresh schema and drops it at the end; without
//! `TOOLAAH_TEST_DB_URL` it prints `SKIP db` and returns.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use common::*;
use sqlx::postgres::PgPoolOptions;
use toolaah_core_bin::wire::wa::{PgReportNames, ReportNames};

const SQL: &[&str] = &["0001_unit_commodity.sql", "0002_party.sql"];

#[tokio::test]
async fn pg_report_names_reads_party_and_commodity_and_missing_rows_are_err() {
    let Some(db) = test_db("cr203_names", SQL).await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let mut c = db.connect().await;
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Asha Pvt Ltd', '24AAAAA0000A1Z5') \
         RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) \
         VALUES ('ASHA', 'Asha Silver Traders', $1) RETURNING id",
    )
    .bind(le)
    .fetch_one(&mut c)
    .await
    .unwrap();
    let silver: i64 = sqlx::query_scalar("SELECT id FROM commodity WHERE code = 'silver'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(db.opts.clone())
        .await
        .unwrap();
    let names = PgReportNames::new(pool.clone());

    assert_eq!(
        names.party_name(party).await.unwrap(),
        "Asha Silver Traders"
    );
    assert_eq!(
        names.commodity(silver).await.unwrap(),
        ("Silver".to_owned(), "kg".to_owned())
    );
    assert!(names.party_name(party + 1000).await.is_err());
    assert!(names.commodity(silver + 1000).await.is_err());

    pool.close().await;
    drop(c);
    db.drop_schema().await;
}
