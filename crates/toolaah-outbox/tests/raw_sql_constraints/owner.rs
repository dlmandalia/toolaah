//! Owner-only operations the app must not reach (data §4, R2-2): TRUNCATE (R24, row triggers do
//! not fire on it, so the revoke is the guard) and DISABLE TRIGGER (R25); and every guard trigger
//! enabled in origin mode (`tgenabled = 'O'`).

use crate::{exec, expect_denied, run, scalar};

#[tokio::test]
async fn r24_truncate_booking_post_and_outbox() {
    run("r24", |db| async move {
        let mut app = db.app().await;
        for t in ["booking_post", "outbox"] {
            expect_denied(exec(&mut app, &format!("truncate {t}")).await);
        }
    })
    .await;
}

/// Only the table owner may ALTER TABLE; PostgreSQL reports `42501 must be owner of table`.
#[tokio::test]
async fn r25_disable_trigger_all() {
    run("r25", |db| async move {
        let mut app = db.app().await;
        for t in ["booking_post", "outbox"] {
            let res = exec(&mut app, &format!("alter table {t} disable trigger all")).await;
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

/// The nine 0205 guard triggers exist on their tables and fire in origin mode.
#[tokio::test]
async fn tgenabled_guards_origin_mode() {
    run("tgenabled", |db| async move {
        let mut su = db.su().await;
        for (table, trigger) in [
            ("outbox", "trg_outbox_bp_attempt"),
            ("outbox", "trg_outbox_bp_no_requeue"),
            ("outbox", "trg_outbox_bp_unknown_done"),
            ("booking_post", "trg_bp_transition"),
            ("trade", "trg_trade_bp_posted"),
            ("booking_post", "trg_bp_dup_vs_trade"),
            ("setting", "trg_setting_bullion_pin"),
            ("outbox", "trg_outbox_bp_no_del"),
            ("booking_post", "trg_bp_no_del"),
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
