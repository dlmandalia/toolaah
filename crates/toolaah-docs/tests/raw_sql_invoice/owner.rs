//! Owner-only operations the app must not reach (data §4): DELETE of a CURRENT invoice (R13),
//! TRUNCATE (R21; row triggers do not fire on it, so the revoke is the guard), DISABLE TRIGGER
//! (R22), an INSERT into the migration-owned `gowa_presend_class` (R23), and every T1-T9 + T2c
//! guard trigger enabled in origin mode (`tgenabled = 'O'`).

use crate::harness::{current, exec, expect_denied, run, scalar};

/// 0208 revokes DELETE on invoice from the app, so the privilege check fires before T3.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r13_delete_current_invoice() {
    run("r13", |db| async move {
        let mut su = db.su().await;
        let id = current(&mut su, "I1", 7, Some(5), None).await;
        let res = exec(
            &mut db.app().await,
            &format!("delete from invoice where id = {id}"),
        )
        .await;
        expect_denied(res);
        let n = scalar(
            &mut su,
            &format!("select count(*) from invoice where id = {id}"),
        )
        .await;
        assert_eq!(n, 1);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r21_truncate_five_tables() {
    run("r21", |db| async move {
        let mut app = db.app().await;
        for t in ["invoice", "outbox", "dest_jid", "banner", "note"] {
            expect_denied(exec(&mut app, &format!("truncate {t}")).await);
        }
    })
    .await;
}

/// Only the table owner may ALTER TABLE; PostgreSQL reports `42501 must be owner of table`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r22_disable_trigger_on_invoice() {
    run("r22", |db| async move {
        let mut app = db.app().await;
        for sql in [
            "alter table invoice disable trigger trg_inv_transition",
            "alter table invoice disable trigger all",
        ] {
            let res = exec(&mut app, sql).await;
            let e = res.expect_err("DISABLE TRIGGER must be denied");
            let sqlx::Error::Database(d) = &e else {
                panic!("expected a database error, got {e}");
            };
            assert_eq!(d.code().as_deref(), Some("42501"), "{e}");
            assert!(d.message().contains("must be owner of table"), "{e}");
        }
    })
    .await;
}

/// `gowa_presend_class` is the one migration-owned catalog (0204); the app may only read it.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r23_insert_migration_owned_catalog() {
    run("r23", |db| async move {
        let res = exec(
            &mut db.app().await,
            "insert into gowa_presend_class (class, evidence_ref) values ('dns_fail', 'app')",
        )
        .await;
        expect_denied(res);
    })
    .await;
}

/// The eleven 0208 guard triggers (T1-T9, T2c, T5b) exist on their tables and fire in origin mode.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn raw_sql_invoice_tgenabled_guards_origin_mode() {
    run("tgenabled", |db| async move {
        let mut su = db.su().await;
        for (table, trigger) in [
            ("invoice", "trg_inv_transition"),
            ("invoice", "trg_inv_current_parent"),
            ("invoice", "trg_inv_no_cycle"),
            ("invoice", "trg_inv_no_del"),
            ("invoice_adjust", "trg_adjust_append"),
            ("note", "trg_note_adjusted"),
            ("note", "trg_note_adj_ref"),
            ("dest_jid", "trg_dest_jid_pin"),
            ("outbox", "trg_outbox_qe"),
            ("outbox", "trg_outbox_qe_del"),
            ("outbox", "trg_qe_banner"),
        ] {
            let n = scalar(
                &mut su,
                &format!(
                    "select count(*) from pg_trigger where tgrelid = '{table}'::regclass \
                     and tgname = '{trigger}' and tgenabled = 'O'"
                ),
            )
            .await;
            assert_eq!(n, 1, "{trigger} on {table} missing or not tgenabled = 'O'");
        }
    })
    .await;
}
