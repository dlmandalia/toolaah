//! query_escalate outbox attacks: the T7 edges (R17), the one-live-row unique (R18), the CLAIMED
//! stamps CHECK (R19), DELETE (R20), the T9 banner at COMMIT (R26), and the migration-owned
//! `gowa_presend_class` (R27).

use sqlx::Connection;

use crate::harness::{
    ask, claim_sql, escalate_sql, escalated, exec, expect_denied, expect_err, expect_one_of, run,
    scalar, state,
};

/// UNKNOWN -> NEW and CLAIMED -> NEW: a query_escalate row never returns to NEW (T7).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r17_back_to_new() {
    run("r17_new", |db| async move {
        let mut su = db.su().await;
        let (_, claimed) = escalated(&mut su, 1).await;
        exec(&mut su, &claim_sql(claimed)).await.unwrap();
        let (_, unknown) = escalated(&mut su, 2).await;
        exec(&mut su, &claim_sql(unknown)).await.unwrap();
        exec(
            &mut su,
            &format!("update outbox set state = 'UNKNOWN' where id = {unknown}"),
        )
        .await
        .unwrap();
        let mut app = db.app().await;
        for id in [claimed, unknown] {
            let res = exec(
                &mut app,
                &format!("update outbox set state = 'NEW', claim_until = null where id = {id}"),
            )
            .await;
            expect_err(res, "P0001", "toolaah:outbox_qe");
        }
    })
    .await;
}

/// CLAIMED -> DEAD. T7 (BEFORE UPDATE) runs before the row CHECK `outbox_qe_no_dead_check`;
/// seen on PostgreSQL 16 with 0207-0208: T7. The DEAD CHECK is accepted too.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r17_to_dead() {
    run("r17_dead", |db| async move {
        let mut su = db.su().await;
        let (_, id) = escalated(&mut su, 1).await;
        exec(&mut su, &claim_sql(id)).await.unwrap();
        let res = exec(
            &mut db.app().await,
            &format!("update outbox set state = 'DEAD' where id = {id}"),
        )
        .await;
        expect_one_of(
            res,
            &[
                ("P0001", "toolaah:outbox_qe"),
                ("23514", "outbox_qe_no_dead_check"),
            ],
        );
        assert_eq!(state(&mut su, id).await, "CLAIMED");
    })
    .await;
}

/// A second live (NEW) query_escalate row for an `ask_id` that already has one.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r18_two_live_rows_same_ask() {
    run("r18", |db| async move {
        let (a, _) = escalated(&mut db.su().await, 1).await;
        let res = exec(&mut db.app().await, &escalate_sql(a)).await;
        expect_err(res, "23505", "uq_outbox_qe_live");
    })
    .await;
}

/// NEW -> CLAIMED with a null `allowlist_version`, then with a null `claim_until`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r19_claimed_without_stamps() {
    run("r19", |db| async move {
        let mut su = db.su().await;
        let (_, id) = escalated(&mut su, 1).await;
        let mut app = db.app().await;
        for set in [
            "allowlist_version = null, claim_until = clock_timestamp() + interval '10 seconds'",
            "allowlist_version = 1, claim_until = null",
        ] {
            let res = exec(
                &mut app,
                &format!("update outbox set state = 'CLAIMED', {set} where id = {id}"),
            )
            .await;
            expect_err(res, "23514", "outbox_qe_claimed_check");
        }
        assert_eq!(state(&mut su, id).await, "NEW");
    })
    .await;
}

/// The app has no DELETE on outbox (0014), so the privilege check fires before T8.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r20_delete_live_query_escalate() {
    run("r20", |db| async move {
        let mut su = db.su().await;
        let (_, id) = escalated(&mut su, 1).await;
        exec(&mut su, &claim_sql(id)).await.unwrap();
        let res = exec(
            &mut db.app().await,
            &format!("delete from outbox where id = {id}"),
        )
        .await;
        expect_denied(res);
        assert_eq!(state(&mut su, id).await, "CLAIMED");
    })
    .await;
}

/// The escalate INSERT with no banner (and the ask still OPEN) is accepted by the statement; T9,
/// deferred, rejects the transaction at COMMIT (M1).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r26_escalate_without_banner_fails_at_commit() {
    run("r26", |db| async move {
        let mut su = db.su().await;
        let a = ask(&mut su, 1, "OPEN").await;
        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        let insert = exec(&mut tx, &escalate_sql(a)).await;
        assert!(insert.is_ok(), "the INSERT itself must pass: {insert:?}");
        expect_err(tx.commit().await, "P0001", "toolaah:qe_banner");
        let n = scalar(
            &mut su,
            &format!("select count(*) from outbox where ask_id = {a}"),
        )
        .await;
        assert_eq!(n, 0);
    })
    .await;
}

/// `gowa_presend_class` is migration-owned (0204 L5): the app may read it but not INSERT, UPDATE
/// or DELETE.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r27_write_gowa_presend_class() {
    run("r27", |db| async move {
        let mut app = db.app().await;
        for sql in [
            "insert into gowa_presend_class (class, evidence_ref) values ('dns_fail', 'app')",
            "update gowa_presend_class set evidence_ref = 'app'",
            "delete from gowa_presend_class",
        ] {
            expect_denied(exec(&mut app, sql).await);
        }
        let n = scalar(
            &mut db.su().await,
            "select count(*) from gowa_presend_class where evidence_ref <> 'app'",
        )
        .await;
        assert_eq!(n, 1);
    })
    .await;
}
