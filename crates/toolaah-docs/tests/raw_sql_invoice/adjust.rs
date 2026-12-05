//! invoice_adjust and DN pointer attacks: the `(old, new)` unique (R9), append-only (R10, T4), and
//! the ADJUSTED ref guards T5 / T5b (R11, R12).

use sqlx::Connection;

use crate::harness::{
    current, dn, exec, expect_err, expect_one_of, received, run, scalar, seed_issuer, supersede,
};

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r09_second_adjust_same_pair() {
    run("r09", |db| async move {
        let mut su = db.su().await;
        let old = current(&mut su, "I1", 7, Some(5), None).await;
        let new = received(&mut su, "I2", Some(7), Some(5), None).await;
        supersede(&mut su, old, new).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "insert into invoice_adjust (old_invoice_id, new_invoice_id, delta_paise, actor, at) \
                 values ({old}, {new}, 100, 'clerk', now())"
            ),
        )
        .await;
        expect_err(
            res,
            "23505",
            "invoice_adjust_old_invoice_id_new_invoice_id_key",
        );
    })
    .await;
}

/// UPDATE and DELETE of a posted adjust row. 0208 grants the app only SELECT and INSERT on
/// invoice_adjust, so the privilege check (42501) runs before T4 can fire; seen on PostgreSQL 16
/// with 0206-0208: 42501 for both. T4 (`toolaah:adjust_append`) is accepted too.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r10_update_or_delete_adjust() {
    run("r10", |db| async move {
        let mut su = db.su().await;
        let old = current(&mut su, "I1", 7, Some(5), None).await;
        let new = received(&mut su, "I2", Some(7), Some(5), None).await;
        supersede(&mut su, old, new).await;
        let mut app = db.app().await;
        for sql in [
            "update invoice_adjust set delta_paise = 1",
            "delete from invoice_adjust",
        ] {
            expect_one_of(
                exec(&mut app, sql).await,
                &[
                    ("P0001", "toolaah:adjust_append"),
                    ("42501", "permission denied"),
                ],
            );
        }
        let n = scalar(
            &mut su,
            "select count(*) from invoice_adjust where delta_paise = 100",
        )
        .await;
        assert_eq!(n, 1);
    })
    .await;
}

/// A DN set ADJUSTED with no stored ref (T5, immediate), and with a ref to an invoice that no
/// adjust row names (T5b, at COMMIT).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r11_adjusted_without_stored_ref() {
    run("r11", |db| async move {
        let mut su = db.su().await;
        seed_issuer(&mut su).await;
        let note = dn(&mut su).await;
        let lone = received(&mut su, "I1", Some(7), Some(5), None).await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!("update note set status = 'ADJUSTED' where id = {note}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:note_adjusted");
        let mut tx = app.begin().await.unwrap();
        exec(
            &mut tx,
            &format!(
                "update note set status = 'ADJUSTED', adjusted_in_invoice_id = {lone} \
                 where id = {note}"
            ),
        )
        .await
        .expect("the UPDATE passes T5; T5b rejects it at COMMIT");
        expect_err(tx.commit().await, "P0001", "toolaah:note_adj_ref");
    })
    .await;
}

/// A DN adjusted in I2 (82 -> 83) is pointed at I3 after a later 83 -> 84 supersede.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r12_rewrite_dn_pointer() {
    run("r12", |db| async move {
        let mut su = db.su().await;
        seed_issuer(&mut su).await;
        let note = dn(&mut su).await;
        let i1 = current(&mut su, "I1", 7, Some(5), None).await;
        let i2 = received(&mut su, "I2", Some(7), Some(5), None).await;
        supersede(&mut su, i1, i2).await;
        exec(
            &mut su,
            &format!(
                "update note set status = 'ADJUSTED', adjusted_in_invoice_id = {i2} where id = {note}"
            ),
        )
        .await
        .unwrap();
        let i3 = received(&mut su, "I3", Some(7), Some(5), None).await;
        supersede(&mut su, i2, i3).await;
        let res = exec(
            &mut db.app().await,
            &format!("update note set adjusted_in_invoice_id = {i3} where id = {note}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:note_adjusted");
    })
    .await;
}
