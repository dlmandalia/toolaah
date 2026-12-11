//! CR-104 (ADR-031 §2 option A): the confirm statements behind the DO block. `DO_CURRENT_REV` reads
//! the current ISSUED revision of a DO as `toolaah_app` (rev 0, rev 1 after a `-Rk` reissue, no
//! row without an ISSUED number), and `INVOICE_LOCK_PAIR` returns `do_id` as its last column.
//! Fixtures are seeded on the owner connection.

use sqlx::{Column, Connection, PgConnection, Row};
use toolaah_docs::invoice::sql::{DO_CURRENT_REV, INVOICE_LOCK_PAIR};

use crate::harness::{exec, received, run, scalar, seed_issuer};

/// `crates/toolaah-do/src/pg/link.rs:26` `DO_NUMBER_INSERT_SQL`; also the revision row insert in
/// `reissue_do` (`crates/toolaah-do/src/pg/store.rs:668`).
const DO_NUMBER_INSERT: &str = "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($1, $2, $3, 'ISSUED', $4)";
/// `crates/toolaah-do/src/pg/store.rs:634` (`reissue_do`: the old version SUPERSEDED).
const VERSION_SUPERSEDE: &str = "UPDATE doc_version SET state = 'SUPERSEDED', version = version + 1, updated_at = now() \
     WHERE id = $1";
/// `crates/toolaah-do/src/pg/store.rs:642` (`reissue_do`: the new ISSUED version).
const VERSION_INSERT: &str = "INSERT INTO doc_version \
     (doc_id, ver, asset_sha256, state, template_ver, snapshot, supersedes_ver) \
     SELECT doc_id, $2, asset_sha256, 'ISSUED', template_ver, $3::jsonb, ver \
     FROM doc_version WHERE id = $1 RETURNING id";
/// `crates/toolaah-do/src/pg/store.rs:655` (`reissue_do`: burn the old number).
const DO_NUMBER_BURN: &str = "UPDATE do_number SET state = 'BURNED' \
     WHERE series_id = $1 AND n = $2 AND rev = $3 AND state = 'ISSUED'";
/// `crates/toolaah-do/src/pg/store.rs:680` (`reissue_do`: move `doc.current_ver`).
const DOC_MOVE: &str = "UPDATE doc SET number = $2, current_ver = $3, version = version + 1, updated_at = now() \
     WHERE id = $1";

/// Issuer 1, its DO series for FY 2026-27 and one asset; returns the series id.
async fn seed_series(c: &mut PgConnection) -> i64 {
    seed_issuer(c).await;
    exec(
        c,
        "insert into asset (sha256, size, chunks, mime, state) \
         values ('\\x01'::bytea, 1, 1, 'application/pdf', 'COMPLETE')",
    )
    .await
    .unwrap();
    scalar(
        c,
        "insert into series (issuer_id, kind, fy, next_no) values (1, 'DO', '2026-27', 2) \
         returning id",
    )
    .await
}

/// A `kind` doc with its ISSUED version 1; returns `(doc id, version id)`.
async fn seed_doc(c: &mut PgConnection, kind: &str) -> (i64, i64) {
    let doc = scalar(
        c,
        &format!(
            "insert into doc (kind, issuer_id, number, current_ver) values ('{kind}', 1, '1', 1) \
             returning id"
        ),
    )
    .await;
    let ver = scalar(
        c,
        &format!(
            "insert into doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) \
             values ({doc}, 1, '\\x01'::bytea, 'ISSUED', 1, '{{}}'::jsonb) returning id"
        ),
    )
    .await;
    (doc, ver)
}

/// DO 1 of `series` at rev 0 on its version 1; returns `(doc id, version id)`.
async fn seed_do(c: &mut PgConnection, series: i64) -> (i64, i64) {
    let (doc, ver) = seed_doc(c, "DO").await;
    sqlx::query(DO_NUMBER_INSERT)
        .bind(series)
        .bind(1_i32)
        .bind(0_i16)
        .bind(ver)
        .execute(c)
        .await
        .unwrap();
    (doc, ver)
}

/// `DO_CURRENT_REV` for `doc`.
async fn current_rev(c: &mut PgConnection, doc: i64) -> Option<i16> {
    sqlx::query_scalar(DO_CURRENT_REV)
        .bind(doc)
        .fetch_optional(c)
        .await
        .unwrap()
}

/// A DO with its rev-0 ISSUED number reads 0.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr104_do_current_rev_reads_rev0() {
    run("cr104_rev0", |db| async move {
        let mut su = db.su().await;
        let series = seed_series(&mut su).await;
        let (doc, _) = seed_do(&mut su, series).await;
        let mut app = db.app().await;
        assert_eq!(current_rev(&mut app, doc).await, Some(0));
    })
    .await;
}

/// After the `reissue_do` statements (old version SUPERSEDED, new ISSUED version, burn rev 0,
/// rev 1 on the new version, `doc.current_ver` moved) the same DO reads 1.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr104_do_current_rev_reads_rev1_after_reissue() {
    run("cr104_rev1", |db| async move {
        let mut su = db.su().await;
        let series = seed_series(&mut su).await;
        let (doc, ver) = seed_do(&mut su, series).await;
        let mut tx = su.begin().await.unwrap();
        sqlx::query(VERSION_SUPERSEDE)
            .bind(ver)
            .execute(&mut *tx)
            .await
            .unwrap();
        let new_ver: i64 = sqlx::query_scalar(VERSION_INSERT)
            .bind(ver)
            .bind(2_i32)
            .bind("{}")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let burned = sqlx::query(DO_NUMBER_BURN)
            .bind(series)
            .bind(1_i32)
            .bind(0_i16)
            .execute(&mut *tx)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(burned, 1);
        sqlx::query(DO_NUMBER_INSERT)
            .bind(series)
            .bind(1_i32)
            .bind(1_i16)
            .bind(new_ver)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(DOC_MOVE)
            .bind(doc)
            .bind("1-R1")
            .bind(2_i32)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let mut app = db.app().await;
        assert_eq!(current_rev(&mut app, doc).await, Some(1));
    })
    .await;
}

/// No row when the current version has no ISSUED number, for a doc that is not a DO, and for an
/// unknown id.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr104_do_current_rev_no_issued_number_is_no_row() {
    run("cr104_no_row", |db| async move {
        let mut su = db.su().await;
        let series = seed_series(&mut su).await;
        let (unnumbered, _) = seed_doc(&mut su, "DO").await;
        let (burned, _) = seed_do(&mut su, series).await;
        exec(&mut su, "update do_number set state = 'BURNED'")
            .await
            .unwrap();
        let (proforma, ver) = seed_doc(&mut su, "PROFORMA").await;
        sqlx::query(DO_NUMBER_INSERT)
            .bind(series)
            .bind(9_i32)
            .bind(0_i16)
            .bind(ver)
            .execute(&mut su)
            .await
            .unwrap();
        let mut app = db.app().await;
        for doc in [unnumbered, burned, proforma, 999_999] {
            assert_eq!(current_rev(&mut app, doc).await, None, "doc {doc}");
        }
    })
    .await;
}

/// The pair lock runs as `toolaah_app` and ends with `do_id`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr104_lock_pair_returns_do_id_last() {
    run("cr104_lock_pair", |db| async move {
        let mut su = db.su().await;
        let a = received(&mut su, "A1", Some(7), Some(41), Some(77)).await;
        let b = received(&mut su, "A2", Some(7), Some(41), None).await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        let rows = sqlx::query(INVOICE_LOCK_PAIR)
            .bind(a.min(b))
            .bind(a.max(b))
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(rows.len(), 2);
        for row in &rows {
            let last = row.len() - 1;
            assert_eq!(row.columns()[last].name(), "do_id");
            let id: i64 = row.get(0);
            let do_id: Option<i64> = row.get(last);
            assert_eq!(do_id, if id == a { Some(77) } else { None });
        }
    })
    .await;
}
