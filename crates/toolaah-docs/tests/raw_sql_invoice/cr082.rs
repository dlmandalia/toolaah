//! CR-082 (0221, ADR-024 amended 07-12 06:45): `uq_inv_live_do` on `do_id` alone, `do_id` set once
//! on an issued row, the `invoice_bar` guard, cap and grants, and the migration precheck. Every
//! attack runs as `toolaah_app`; fixtures are seeded on the owner connection.

use sqlx::Connection;
use toolaah_docs::invoice::sql::INVOICE_BAR_INSERT;

use crate::harness::{
    current, exec, expect_denied, expect_err, expect_one_of, received, run, run_before, scalar,
};

/// A RECEIVED invoice on party 7 / booking `booking` issued by the R-6 first-CURRENT CAS
/// (`issued_at` stamped); returns its id.
async fn issued(c: &mut sqlx::PgConnection, no: &str, booking: i64) -> i64 {
    let id = received(c, no, Some(7), Some(booking), None).await;
    exec(
        c,
        &format!(
            "update invoice set status = 'CURRENT', is_current = true, chain_root_id = id, \
             issued_at = clock_timestamp(), version = version + 1 where id = {id}"
        ),
    )
    .await
    .unwrap();
    id
}

fn set_do(id: i64, do_id: &str) -> String {
    format!("update invoice set do_id = {do_id}, version = version + 1 where id = {id}")
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_bar_insert_select_ok_update_delete_truncate_denied() {
    run("cr082_bar_grants", |db| async move {
        let id = received(&mut db.su().await, "I1", Some(7), Some(5), None).await;
        let mut app = db.app().await;
        let n = sqlx::query(INVOICE_BAR_INSERT)
            .bind(id)
            .bind(r#"{"net_paise":"100","bars":[{"bar_no":"B1","weight":"10000"},{"bar_no":"B2","weight":"-5"}]}"#)
            .execute(&mut app)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 2);
        let sum = scalar(
            &mut app,
            &format!("select sum(weight_e4)::bigint from invoice_bar where invoice_id = {id}"),
        )
        .await;
        assert_eq!(sum, 9995);
        // No bars key, or an empty array: nothing inserted.
        for payload in ["{}", r#"{"bars":[]}"#] {
            let n = sqlx::query(INVOICE_BAR_INSERT)
                .bind(id)
                .bind(payload)
                .execute(&mut app)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, 0, "{payload}");
        }
        expect_denied(exec(&mut app, "update invoice_bar set weight_e4 = 1").await);
        expect_denied(exec(&mut app, "delete from invoice_bar").await);
        expect_denied(exec(&mut app, "truncate invoice_bar").await);
    })
    .await;
}

/// A missing `bar_no` or a non-integer weight fails the one statement; nothing is kept.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_bar_insert_bad_bar_fails_whole_statement() {
    run("cr082_bar_bad", |db| async move {
        let id = received(&mut db.su().await, "I1", Some(7), Some(5), None).await;
        let mut app = db.app().await;
        for (payload, state) in [
            (
                r#"{"bars":[{"bar_no":"B1","weight":"1"},{"weight":"2"}]}"#,
                "23502",
            ),
            (
                r#"{"bars":[{"bar_no":"B1","weight":"1"},{"bar_no":"B2","weight":"1.5"}]}"#,
                "22P02",
            ),
            (
                r#"{"bars":[{"bar_no":"B1","weight":"1"},{"bar_no":"B2"}]}"#,
                "23502",
            ),
        ] {
            let res = sqlx::query(INVOICE_BAR_INSERT)
                .bind(id)
                .bind(payload)
                .execute(&mut app)
                .await;
            let e = res.expect_err(payload);
            let code = e.as_database_error().and_then(|d| d.code()).unwrap();
            assert_eq!(code, state, "{payload}");
        }
        let n = scalar(&mut app, "select count(*) from invoice_bar").await;
        assert_eq!(n, 0);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_bar_insert_on_issued_invoice() {
    run("cr082_bar_issued", |db| async move {
        let id = issued(&mut db.su().await, "I1", 5).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "insert into invoice_bar (invoice_id, bar_no, weight_e4) values ({id}, 'B1', 1)"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:invoice_issued");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_bar_cap_129_fails_128_commits() {
    run("cr082_bar_cap", |db| async move {
        let mut su = db.su().await;
        let a = received(&mut su, "I1", Some(7), Some(5), None).await;
        let b = received(&mut su, "I2", Some(7), Some(6), None).await;
        let mut app = db.app().await;
        let insert = |id: i64, n: i32| {
            format!(
                "insert into invoice_bar (invoice_id, bar_no, weight_e4) \
                 select {id}, 'B' || g, 1 from generate_series(1, {n}) g"
            )
        };
        expect_err(
            exec(&mut app, &insert(a, 129)).await,
            "P0001",
            "toolaah:invoice_bar_cap",
        );
        let kept = scalar(
            &mut app,
            &format!("select count(*) from invoice_bar where invoice_id = {a}"),
        )
        .await;
        assert_eq!(kept, 0);
        exec(&mut app, &insert(b, 128)).await.unwrap();
        let kept = scalar(
            &mut app,
            &format!("select count(*) from invoice_bar where invoice_id = {b}"),
        )
        .await;
        assert_eq!(kept, 128);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_bar_duplicate_bar_no() {
    run("cr082_bar_dup", |db| async move {
        let id = received(&mut db.su().await, "I1", Some(7), Some(5), None).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "insert into invoice_bar (invoice_id, bar_no, weight_e4) \
                 values ({id}, 'B1', 1), ({id}, 'B1', 2)"
            ),
        )
        .await;
        expect_err(res, "23505", "invoice_bar_pkey");
    })
    .await;
}

/// One live invoice per DO: a second CURRENT on the same `do_id` clashes even on another party.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_two_current_same_do_different_parties() {
    run("cr082_live_do", |db| async move {
        let mut su = db.su().await;
        current(&mut su, "I1", 7, None, Some(9)).await;
        let id = received(&mut su, "I2", Some(8), None, Some(9)).await;
        let res = exec(&mut db.app().await, &crate::harness::first_current_sql(id)).await;
        expect_err(res, "23505", "uq_inv_live_do");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_issued_do_id_set_once() {
    run("cr082_do_once", |db| async move {
        let id = issued(&mut db.su().await, "I1", 5).await;
        let mut app = db.app().await;
        // NULL -> value commits, then the same value again (the idempotent stamp) commits.
        for _ in 0..2 {
            let mut tx = app.begin().await.unwrap();
            exec(&mut tx, &set_do(id, "77")).await.unwrap();
            tx.commit().await.unwrap();
        }
        let (do_id, version) = (
            scalar(
                &mut app,
                &format!("select do_id from invoice where id = {id}"),
            )
            .await,
            scalar(
                &mut app,
                &format!("select version::bigint from invoice where id = {id}"),
            )
            .await,
        );
        assert_eq!((do_id, version), (77, 4));
        // value -> another value, and value -> NULL.
        for to in ["78", "null"] {
            expect_one_of(
                exec(&mut app, &set_do(id, to)).await,
                &[
                    ("P0001", "toolaah:invoice_issued"),
                    ("P0001", "toolaah:inv_transition"),
                ],
            );
        }
        // Any other content column stays frozen.
        let res = exec(
            &mut app,
            &format!("update invoice set payload = '{{}}', version = version + 1 where id = {id}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:invoice_issued");
        let do_id = scalar(
            &mut app,
            &format!("select do_id from invoice where id = {id}"),
        )
        .await;
        assert_eq!(do_id, 77);
    })
    .await;
}

/// T1 set-once on an unissued row too: a RECEIVED row's `do_id` never changes once set.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_received_do_id_set_once() {
    run("cr082_t1_once", |db| async move {
        let id = received(&mut db.su().await, "I1", Some(7), Some(5), Some(77)).await;
        let res = exec(&mut db.app().await, &set_do(id, "78")).await;
        expect_err(res, "P0001", "toolaah:inv_transition");
    })
    .await;
}

/// With every file before 0221 applied and two CURRENT invoices on one DO (other parties), 0221
/// aborts and the 0206 index stays `(party_id, do_id)`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr082_precheck_aborts_migration() {
    run_before("cr082_precheck", Some("0221"), |db| async move {
        let mut su = db.su().await;
        current(&mut su, "I1", 7, None, Some(9)).await;
        current(&mut su, "I2", 8, None, Some(9)).await;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let sql = std::fs::read_to_string(dir.join("0221_invoice_do_link.sql")).unwrap();
        let res = exec(&mut su, &sql).await;
        expect_err(res, "P0001", "uq_inv_live_do");
        // The script's BEGIN leaves the session in the aborted block.
        exec(&mut su, "rollback").await.unwrap();
        let def: String = sqlx::query_scalar("select pg_get_indexdef('uq_inv_live_do'::regclass)")
            .fetch_one(&mut su)
            .await
            .unwrap();
        assert!(def.contains("(party_id, do_id)"), "{def}");
        let bar: Option<String> = sqlx::query_scalar("select to_regclass('invoice_bar')::text")
            .fetch_one(&mut su)
            .await
            .unwrap();
        assert_eq!(bar, None);
    })
    .await;
}
