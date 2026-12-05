//! Outbox attacks: T1 (R1, R2), T2 (R3, R4, R19), `uq_outbox_live_idem` (R5), T7 (R18) and the
//! deferred UNKNOWN->DONE parent guard (R23).

use sqlx::Connection;

use crate::{bp, exec, expect_denied, expect_err, ob, run};

#[tokio::test]
async fn r01_attempt_no_not_attempt_seq() {
    run("r01", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "SENDING", 0).await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!(
                "insert into outbox (kind, payload, booking_post_id, attempt_no, idem_key) \
                 values ('booking_post', '{{}}', {id}, 2, 'k1')"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_attempt");
    })
    .await;
}

#[tokio::test]
async fn r02_insert_when_parent_held_unposted() {
    run("r02", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "HELD_UNPOSTED", 3).await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!(
                "insert into outbox (kind, payload, booking_post_id, attempt_no, idem_key) \
                 values ('booking_post', '{{}}', {id}, 1, 'k1')"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_attempt");
    })
    .await;
}

#[tokio::test]
async fn r03_unknown_outbox_back_to_new() {
    run("r03", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "UNKNOWN").await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!("update outbox set state = 'NEW' where id = {row}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_no_requeue");
    })
    .await;
}

#[tokio::test]
async fn r04_booking_outbox_set_dead() {
    run("r04", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "CLAIMED").await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!("update outbox set state = 'DEAD' where id = {row}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_no_requeue");
    })
    .await;
}

/// The allowed `/fail` retry bumps `attempt_seq`; inserting attempt 2 while attempt 1 is still
/// CLAIMED makes two live rows of one `idem_key`.
#[tokio::test]
async fn r05_two_live_rows_same_idem_key() {
    run("r05", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        ob(&mut su, id, 1, "k1", "CLAIMED").await;
        let mut app = db.app().await;
        exec(
            &mut app,
            &format!(
                "update booking_post set auto_attempts = 1, attempt_seq = 2, version = version + 1 \
                 where id = {id}"
            ),
        )
        .await
        .unwrap();
        let res = exec(
            &mut app,
            &format!(
                "insert into outbox (kind, payload, booking_post_id, attempt_no, idem_key) \
                 values ('booking_post', '{{}}', {id}, 2, 'k1')"
            ),
        )
        .await;
        expect_err(res, "23505", "uq_outbox_live_idem");
    })
    .await;
}

/// As `toolaah_app` the DELETE has no privilege; as `toolaah_ops` (DELETE on outbox) T7 rejects a
/// CLAIMED row.
#[tokio::test]
async fn r18_delete_claimed_booking_outbox() {
    run("r18", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "CLAIMED").await;
        let del = format!("delete from outbox where id = {row}");
        expect_denied(exec(&mut db.app().await, &del).await);
        expect_err(
            exec(&mut db.ops().await, &del).await,
            "P0001",
            "toolaah:bp_no_del",
        );
    })
    .await;
}

#[tokio::test]
async fn r19_kind_to_booking_post_or_immutable_cols() {
    run("r19", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let other = bp(&mut su, "k2", "02", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "NEW").await;
        let generic = crate::scalar(
            &mut su,
            "insert into outbox (kind, payload) values ('wa_reply', '{}') returning id",
        )
        .await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            &format!(
                "update outbox set kind = 'booking_post', booking_post_id = {other}, attempt_no = 1, \
                 idem_key = 'k2' where id = {generic}"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_no_requeue");
        for set in [
            format!("booking_post_id = {other}"),
            "attempt_no = 2".to_owned(),
            "idem_key = 'k9'".to_owned(),
        ] {
            let res = exec(
                &mut app,
                &format!("update outbox set {set} where id = {row}"),
            )
            .await;
            expect_err(res, "P0001", "toolaah:bp_no_requeue");
        }
    })
    .await;
}

/// (1) Parent to POSTED, then outbox UNKNOWN->DONE in the same txn: COMMIT succeeds.
#[tokio::test]
async fn r23_1_posted_then_unknown_done_commits() {
    run("r23_1", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "UNKNOWN").await;
        exec(
            &mut su,
            &format!(
                "update booking_post set state = 'SEND_UNKNOWN', version = version + 1 where id = {id}"
            ),
        )
        .await
        .unwrap();
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        exec(
            &mut tx,
            &format!(
                "update booking_post set state = 'POSTED', ack_kind = 'device', ack_outbox_id = {row}, \
                 ack_at = now(), posted_at = now(), version = version + 1 where id = {id}"
            ),
        )
        .await
        .unwrap();
        exec(
            &mut tx,
            &format!("update outbox set state = 'DONE' where id = {row}"),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let done = crate::scalar(
            &mut su,
            &format!("select count(*) from outbox where id = {row} and state = 'DONE'"),
        )
        .await;
        assert_eq!(done, 1);
    })
    .await;
}

/// (2) Outbox UNKNOWN->DONE with the parent still SENDING: the UPDATE succeeds, the COMMIT fails.
#[tokio::test]
async fn r23_2_unknown_done_parent_sending_fails_at_commit() {
    run("r23_2", |db| async move {
        let mut su = db.su().await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let row = ob(&mut su, id, 1, "k1", "UNKNOWN").await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        exec(
            &mut tx,
            &format!("update outbox set state = 'DONE' where id = {row}"),
        )
        .await
        .unwrap();
        expect_err(tx.commit().await, "P0001", "toolaah:bp_unknown_done");
        let unknown = crate::scalar(
            &mut su,
            &format!("select count(*) from outbox where id = {row} and state = 'UNKNOWN'"),
        )
        .await;
        assert_eq!(unknown, 1);
    })
    .await;
}
