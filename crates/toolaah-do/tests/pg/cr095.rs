//! CR-095 (ADR-030; AC-05, AC-06, AC-08): a repeat pack of the same trades returns the issued DO
//! and writes nothing, the `do_id` stamp only fills an unset `do_id`, and the DO number is the
//! invoice number's trailing digits without leading zeros.

use toolaah_do::pg::INVOICE_STAMP_SQL;

use crate::cr082::{base, ctx, linked, pack_body, service};

#[tokio::test]
async fn cr095_repeat_pack_replays_the_issued_do_with_no_write() {
    let Some((db, issuer, t, inv)) = linked("cr095_replay").await else {
        return;
    };
    let mut first_ctx = ctx();
    first_ctx.msg_id = Some("ui-cr095-1".into());
    let first = service(&db, issuer)
        .pack(&first_ctx, pack_body(&[t]))
        .await
        .unwrap();
    let link = db.invoice_link(inv).await;
    assert_eq!(link.0, Some(first.id.get()));
    let counts = db.counts().await;
    let packed = db.pack_counts().await;
    let snapshot = db.snapshot().await;
    assert_eq!(db.alerts().await, (0, 1, 0));

    let mut again = ctx();
    again.msg_id = Some("ui-cr095-2".into());
    let second = service(&db, issuer)
        .pack(&again, pack_body(&[t]))
        .await
        .unwrap();
    assert_eq!(second, first);
    assert_eq!(db.counts().await, counts);
    assert_eq!(
        db.pack_counts().await,
        packed,
        "no doc, number, asset or event"
    );
    assert_eq!(db.snapshot().await, snapshot);
    assert_eq!(db.invoice_link(inv).await, link);
    // Still one `do_packed` event, no `do_invoice_conflict` event, no LKS outbox row.
    assert_eq!(db.alerts().await, (0, 1, 0));
    let packed_events: i64 =
        sqlx::query_scalar("SELECT count(*) FROM event WHERE action = 'do_packed'")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(packed_events, 1);
    db.drop_schema().await;
}

/// The stamp fills only an unset `do_id`: on an invoice already linked it hits 0 rows for the same
/// DO id and for another one (replaces `cr082_idempotent_stamp_same_do`).
#[tokio::test]
async fn cr095_stamp_on_a_linked_invoice_hits_zero_rows() {
    let Some((db, issuer, t, inv)) = linked("cr095_stamp").await else {
        return;
    };
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    let link = db.invoice_link(inv).await;
    assert_eq!(link, (Some(r.id.get()), 3));
    for do_id in [r.id.get(), r.id.get() + 1] {
        let n = sqlx::query(INVOICE_STAMP_SQL)
            .bind(inv)
            .bind(do_id)
            .execute(&db.pool)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 0, "do_id {do_id}");
    }
    assert_eq!(db.invoice_link(inv).await, link);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr095_do_number_from_invoice_no_without_leading_zeros() {
    let Some((db, issuer, party, t)) = base("cr095_inv_no").await else {
        return;
    };
    db.seed_invoice_bars(
        "INV/0045",
        party,
        Some(t),
        r#"{"net_paise":0}"#,
        &[("B1", 300_000)],
    )
    .await;
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    let (number, n, rev, snap_no): (String, i32, i16, String) = sqlx::query_as(
        "SELECT d.number, dn.n, dn.rev, dv.snapshot ->> 'invoice_no' FROM doc d \
         JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver \
         JOIN do_number dn ON dn.doc_version_id = dv.id WHERE d.id = $1",
    )
    .bind(r.id.get())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((number.as_str(), n, rev), ("45", 45, 0));
    assert_eq!(snap_no, "INV/0045");
    db.drop_schema().await;
}
