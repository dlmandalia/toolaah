//! Settings attacks: T6 Bullion JID pin on `lks_jid_allowlist` (R14, R21) and the L5
//! `gowa_presend_class` revoke (R22).

use crate::{bp, exec, expect_denied, expect_err, run, seed_pin};

/// UPDATE of the latest `lks_jid_allowlist` that drops the pinned JID while a booking is live.
#[tokio::test]
async fn r14_remove_bullion_jid_while_live() {
    run("r14", |db| async move {
        let mut su = db.su().await;
        seed_pin(&mut su).await;
        bp(&mut su, "k1", "01", "SENDING", 0).await;
        let res = exec(
            &mut db.app().await,
            "update setting set value = '[\"other@g.us\"]' where key = 'lks_jid_allowlist' and ver = 2",
        )
        .await;
        expect_err(res, "P0001", "toolaah:bullion_pin");
    })
    .await;
}

/// INSERT of a new allowlist version without the pinned JID trips T6; DELETE has no privilege.
#[tokio::test]
async fn r21_insert_or_delete_allowlist_while_live() {
    run("r21", |db| async move {
        let mut su = db.su().await;
        seed_pin(&mut su).await;
        bp(&mut su, "k1", "01", "SENDING", 0).await;
        let mut app = db.app().await;
        let res = exec(
            &mut app,
            "insert into setting (key, ver, value, set_by) \
             values ('lks_jid_allowlist', 3, '[\"other@g.us\"]', 'u1')",
        )
        .await;
        expect_err(res, "P0001", "toolaah:bullion_pin");
        expect_denied(
            exec(
                &mut app,
                "delete from setting where key = 'lks_jid_allowlist'",
            )
            .await,
        );
    })
    .await;
}

#[tokio::test]
async fn r22_app_writes_gowa_presend_class() {
    run("r22", |db| async move {
        let mut app = db.app().await;
        for sql in [
            "insert into gowa_presend_class (class, evidence_ref) values ('timeout', 'x')",
            "update gowa_presend_class set evidence_ref = 'x' where class = 'local_log'",
            "delete from gowa_presend_class where class = 'local_log'",
        ] {
            expect_denied(exec(&mut app, sql).await);
        }
    })
    .await;
}
