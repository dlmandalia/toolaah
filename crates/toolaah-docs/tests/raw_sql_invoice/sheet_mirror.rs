//! The invoice sheet-mirror outbox row is keyed by the confirm pair (G4 R2-2): a second row with
//! the same `idem_key` is rejected whatever its state (R30).

use crate::harness::{exec, expect_err, run};

/// The first row is DONE, so only `uq_outbox_inv_sheet` (not the live-idem index) can reject.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r30_second_sheet_mirror_same_idem_key() {
    run("r30", |db| async move {
        exec(
            &mut db.su().await,
            "insert into outbox (kind, payload, state, idem_key) \
             values ('invoice_sheet_mirror', '{}', 'DONE', 'inv:1:2')",
        )
        .await
        .unwrap();
        let res = exec(
            &mut db.app().await,
            "insert into outbox (kind, payload, idem_key) \
             values ('invoice_sheet_mirror', '{}', 'inv:1:2')",
        )
        .await;
        expect_err(res, "23505", "uq_outbox_inv_sheet");
    })
    .await;
}
