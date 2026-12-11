//! booking_post attacks: the CHECKs (R9, R15, R16), T3 (R10-R12), T5 (R13) and the allowed
//! re-confirm after DROPPED (R17).

use crate::{BULLION, DAY, bp, exec, expect_err, run, scalar, seed_party, trade_sql};

/// An app-side INSERT of a SENDING booking_post with `dup_key` `\x<dup>`; `extra` adds columns.
fn insert_sql(idem: &str, dup: &str, extra_cols: &str, extra_vals: &str) -> String {
    format!(
        "insert into booking_post (idem_key, dup_key, state, attempt_seq, chat_jid, trade_day, payload, \
         payload_sha256{extra_cols}) values ('{idem}', '\\x{dup}', 'SENDING', 1, '{BULLION}', '{DAY}', \
         '{{}}', '\\x00'{extra_vals})"
    )
}

#[tokio::test]
async fn r09_auto_attempts_four() {
    run("r09", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "SENDING", 3).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update booking_post set auto_attempts = 4, version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "23514", "booking_post_auto_attempts_check");
    })
    .await;
}

#[tokio::test]
async fn r10_posted_to_sending() {
    run("r10", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "POSTED", 0).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update booking_post set state = 'SENDING', version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_edge");
    })
    .await;
}

#[tokio::test]
async fn r11_version_not_plus_one() {
    run("r11", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "SENDING", 0).await;
        let mut app = db.app().await;
        for version in ["version", "version + 2"] {
            let res = exec(
                &mut app,
                &format!(
                    "update booking_post set auto_attempts = 1, version = {version} where id = {id}"
                ),
            )
            .await;
            expect_err(res, "P0001", "toolaah:bp_edge");
        }
    })
    .await;
}

/// Clerk resend from SEND_UNKNOWN that zeroes `auto_attempts` without `manual_resends + 1`.
#[tokio::test]
async fn r12_auto_attempts_reset_without_manual_resend() {
    run("r12", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "SEND_UNKNOWN", 2).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update booking_post set state = 'SENDING', auto_attempts = 0, attempt_seq = 2, \
                 version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_edge");
    })
    .await;
}

#[tokio::test]
async fn r13_dup_key_already_in_trade() {
    run("r13", |db| async move {
        let mut su = db.su().await;
        seed_party(&mut su).await;
        exec(&mut su, &trade_sql(1, DAY, "0d", None)).await.unwrap();
        let res = exec(&mut db.app().await, &insert_sql("k1", "0d", "", "")).await;
        expect_err(res, "23505", "toolaah:bp_dup_trade");
    })
    .await;
}

/// Clerk mark-sent from SEND_UNKNOWN without `acked_by` and `seen_in_group`.
#[tokio::test]
async fn r15_clerk_ack_without_acked_by_or_seen() {
    run("r15", |db| async move {
        let id = bp(&mut db.su().await, "k1", "01", "SEND_UNKNOWN", 0).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "update booking_post set state = 'POSTED', ack_kind = 'clerk', ack_at = now(), \
                 posted_at = now(), version = version + 1 where id = {id}"
            ),
        )
        .await;
        expect_err(res, "23514", "booking_post_check1");
    })
    .await;
}

#[tokio::test]
async fn r16_dest_class_wa_jid() {
    run("r16", |db| async move {
        let res = exec(
            &mut db.app().await,
            &insert_sql("k1", "01", ", dest_class", ", 'wa_jid'"),
        )
        .await;
        expect_err(res, "23514", "booking_post_dest_class_check");
    })
    .await;
}

/// Allowed: a re-confirm reuses `dup_key`/`dup_seq` once the old row is DROPPED.
#[tokio::test]
async fn r17_reconfirm_after_dropped_allowed() {
    run("r17", |db| async move {
        let mut su = db.su().await;
        bp(&mut su, "k1", "01", "DROPPED", 0).await;
        exec(&mut db.app().await, &insert_sql("k2", "01", "", ""))
            .await
            .unwrap();
        let live = scalar(
            &mut su,
            "select count(*) from booking_post where dup_key = '\\x01' and dup_seq = 0 \
             and state = 'SENDING'",
        )
        .await;
        assert_eq!(live, 1);
    })
    .await;
}
