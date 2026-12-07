//! Invoice attacks: the R3-1 and drift CHECKs (R1, R2, R6), the live-key, chain and identity
//! uniques (R3-R5, R7), `supersedes_id` clash and cycle (R8), the self-reference CHECK (R28), and
//! the two allowed cases (R24, R25).

use sqlx::Connection;

use crate::harness::{
    current, exec, expect_err, first_current_sql, received, run, scalar, supersede,
};

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r01_current_without_booking_or_do() {
    run("r01", |db| async move {
        let res = exec(
            &mut db.app().await,
            "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id) \
             values (1, 'I1', '2026-27', 'CURRENT', true, 7)",
        )
        .await;
        expect_err(res, "23514", "invoice_current_keys_check");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r02_current_with_null_party() {
    run("r02", |db| async move {
        let res = exec(
            &mut db.app().await,
            "insert into invoice (issuer_id, invoice_no, fy, status, is_current, booking_id) \
             values (1, 'I1', '2026-27', 'CURRENT', true, 5)",
        )
        .await;
        expect_err(res, "23514", "invoice_current_keys_check");
    })
    .await;
}

/// The first-CURRENT CAS of a second invoice on the same party + booking.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r03_two_current_same_party_booking() {
    run("r03", |db| async move {
        let mut su = db.su().await;
        current(&mut su, "I1", 7, Some(5), None).await;
        let id = received(&mut su, "I2", Some(7), Some(5), None).await;
        let res = exec(&mut db.app().await, &first_current_sql(id)).await;
        expect_err(res, "23505", "uq_inv_live_booking");
    })
    .await;
}

/// The first-CURRENT CAS of a second invoice on the same DO (here also the same party; CR-082 0221
/// keys `uq_inv_live_do` on `do_id` alone, see `cr082_two_current_same_do_different_parties`).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r04_two_current_same_party_do() {
    run("r04", |db| async move {
        let mut su = db.su().await;
        current(&mut su, "I1", 7, None, Some(9)).await;
        let id = received(&mut su, "I2", Some(7), None, Some(9)).await;
        let res = exec(&mut db.app().await, &first_current_sql(id)).await;
        expect_err(res, "23505", "uq_inv_live_do");
    })
    .await;
}

/// A second CURRENT on another key that names the first one's `chain_root_id`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r05_two_current_same_chain_root() {
    run("r05", |db| async move {
        let mut su = db.su().await;
        let root = current(&mut su, "I1", 7, Some(5), None).await;
        let id = received(&mut su, "I2", Some(7), Some(6), None).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update invoice set status = 'CURRENT', is_current = true, chain_root_id = {root}, \
                 version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "23505", "uq_inv_chain");
    })
    .await;
}

/// `is_current` true on a RECEIVED row, and false on a CURRENT row.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r06_is_current_status_drift() {
    run("r06", |db| async move {
        let mut app = db.app().await;
        for (no, status, is_current) in [("I1", "RECEIVED", true), ("I2", "CURRENT", false)] {
            let res = exec(
                &mut app,
                &format!(
                    "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, \
                     booking_id) values (1, '{no}', '2026-27', '{status}', {is_current}, 7, 5)"
                ),
            )
            .await;
            expect_err(res, "23514", "invoice_is_current_check");
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r07_issuer_no_fy_clash() {
    run("r07", |db| async move {
        received(&mut db.su().await, "I1", Some(7), Some(5), None).await;
        let res = exec(
            &mut db.app().await,
            "insert into invoice (issuer_id, invoice_no, fy, status, is_current) \
             values (1, 'I1', '2026-27', 'RECEIVED', false)",
        )
        .await;
        expect_err(res, "23505", "invoice_issuer_id_invoice_no_fy_key");
    })
    .await;
}

/// A third invoice names the same `supersedes_id` as the committed supersede.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r08_supersedes_id_clash() {
    run("r08_clash", |db| async move {
        let mut su = db.su().await;
        let old = current(&mut su, "I1", 7, Some(5), None).await;
        let new = received(&mut su, "I2", Some(7), Some(5), None).await;
        supersede(&mut su, old, new).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "insert into invoice (issuer_id, invoice_no, fy, status, is_current, supersedes_id) \
                 values (1, 'I3', '2026-27', 'RECEIVED', false, {old})"
            ),
        )
        .await;
        expect_err(res, "23505", "uq_inv_supersedes");
    })
    .await;
}

/// I2 supersedes I1; setting I1 to supersede I2 closes a two-row cycle. The UPDATE passes T1
/// (`supersedes_id` set once from NULL) and T2c rejects it at COMMIT.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r08_supersedes_id_cycle() {
    run("r08_cycle", |db| async move {
        let mut su = db.su().await;
        let a = received(&mut su, "I1", Some(7), Some(5), None).await;
        let b = scalar(
            &mut su,
            &format!(
                "insert into invoice (issuer_id, invoice_no, fy, status, is_current, supersedes_id) \
                 values (1, 'I2', '2026-27', 'RECEIVED', false, {a}) returning id"
            ),
        )
        .await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        exec(
            &mut tx,
            &format!(
                "update invoice set supersedes_id = {b}, version = version + 1 where id = {a}"
            ),
        )
        .await
        .unwrap();
        expect_err(tx.commit().await, "P0001", "toolaah:inv_no_cycle");
        let linked = scalar(
            &mut su,
            &format!("select count(*) from invoice where id = {a} and supersedes_id is not null"),
        )
        .await;
        assert_eq!(linked, 0);
    })
    .await;
}

/// Party 7 with `booking_id = 5` on one invoice and `do_id = 5` on another: the id spaces are not
/// coalesced, so both commit as CURRENT.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r24_party_booking_5_and_party_do_5_both_current() {
    run("r24", |db| async move {
        let mut su = db.su().await;
        let a = received(&mut su, "I1", Some(7), Some(5), None).await;
        let b = received(&mut su, "I2", Some(7), None, Some(5)).await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        exec(&mut tx, &first_current_sql(a)).await.unwrap();
        exec(&mut tx, &first_current_sql(b)).await.unwrap();
        tx.commit().await.unwrap();
        let n = scalar(
            &mut su,
            "select count(*) from invoice where status = 'CURRENT' and is_current",
        )
        .await;
        assert_eq!(n, 2);
    })
    .await;
}

/// RECEIVED -> CURRENT with `chain_root_id = id` and no `supersedes_id` commits.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r25_first_current_without_supersedes_id() {
    run("r25", |db| async move {
        let mut su = db.su().await;
        let id = received(&mut su, "I1", Some(7), Some(5), None).await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        exec(&mut tx, &first_current_sql(id)).await.unwrap();
        tx.commit().await.unwrap();
        let n = scalar(
            &mut su,
            &format!(
                "select count(*) from invoice where id = {id} and status = 'CURRENT' \
                 and chain_root_id = id and supersedes_id is null and version = 2"
            ),
        )
        .await;
        assert_eq!(n, 1);
    })
    .await;
}

/// `supersedes_id = id`: T1 lets `supersedes_id` be set once, the CHECK rejects the self-reference.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r28_supersedes_self() {
    run("r28", |db| async move {
        let id = received(&mut db.su().await, "I1", Some(7), Some(5), None).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update invoice set supersedes_id = id, version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "23514", "invoice_supersedes_self_check");
    })
    .await;
}
