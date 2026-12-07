//! CR-086 DO collector (ADR-026): rule 9 takes the authority letter and the presented collector from
//! the request; a passing pack stores one `do_collector` row (0222) in the DO txn; a blocked check
//! or a failed pack writes none; a past collector is never picked from history; the row holds only
//! the last 4 digits and the app can only SELECT and INSERT it.

use std::sync::Arc;

use toolaah_do::checks::COLLECTOR_MISMATCH;
use toolaah_do::pg::PgDoService;
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, Error, ErrorCode, Source,
    WriteCtx,
};
use toolaah_types::{TradeId, VaultId};

use crate::adapters::{EventLedger, FakeAsks, FakeSettings, FixedClock, PgTestDb};
use crate::harness::{TestDb, test_db};
use crate::store::{INVOICE_NO, store};

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn service(db: &TestDb, issuer: i64) -> Arc<dyn DoService> {
    Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        Arc::new(EventLedger::default()),
        Arc::new(FakeAsks),
        Arc::new(FixedClock),
        Arc::new(FakeSettings::new(Some(issuer))),
    ))
}

fn letter() -> AuthorityLetter {
    AuthorityLetter::new(
        "Ramesh  Kumar".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
        "AL-1".to_owned(),
    )
}

fn presented() -> Collector {
    Collector::new(
        " ramesh kumar ".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
    )
}

fn body(t: i64, collector: Option<Collector>, letter: Option<AuthorityLetter>) -> DoCreate {
    DoCreate::new(vec![TradeId::new(t)], VaultId::new(1)).with_collector(collector, letter)
}

fn assert_collector_mismatch(e: &Error) {
    assert_eq!(e.code, ErrorCode::BlockedDo, "{e:?}");
    assert_eq!(e.fields.len(), 1, "{e:?}");
    assert_eq!(
        (e.fields[0].path.as_ref(), e.fields[0].rule.as_ref()),
        ("collector", COLLECTOR_MISMATCH)
    );
}

async fn collector_rows(db: &TestDb) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM do_collector")
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

/// A priced trade of `party` with one allotted bar `bar_no`/300000 and a CURRENT invoice `no` on its
/// booking with the same bar and `net_paise` 0, so rules 1 to 8 pass. Returns the trade id.
async fn linked_trade(db: &TestDb, party: i64, no: &str, bar_no: &str) -> i64 {
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    db.set_bar_no(bar, bar_no).await;
    db.seed_invoice_bars(
        no,
        party,
        Some(t),
        r#"{"net_paise":0}"#,
        &[(bar_no, 300_000)],
    )
    .await;
    t
}

/// Issuer, party and one linked trade on invoice [`INVOICE_NO`].
async fn linked(name: &str) -> Option<(TestDb, i64, i64, i64)> {
    let db = test_db(name).await?;
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let t = linked_trade(&db, party, INVOICE_NO, "B1").await;
    Some((db, issuer, party, t))
}

#[tokio::test]
async fn cr086_ac1_match_packs_and_stores() {
    let Some((db, issuer, _party, t)) = linked("cr086_match").await else {
        return;
    };
    let svc = service(&db, issuer);
    let req = body(t, Some(presented()), Some(letter()));
    svc.checks(&req).await.unwrap();
    let r = svc.pack(&ctx(), req).await.unwrap();

    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT collector_name, aadhaar_last4, letter_ref FROM do_collector WHERE doc_id = $1",
    )
    .bind(r.id.get())
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            "Ramesh  Kumar".to_owned(),
            "0912".to_owned(),
            "AL-1".to_owned()
        )]
    );
    assert_eq!(collector_rows(&db).await, 1);

    let s = store(&db, FakeSettings::new(Some(issuer)));
    let got = s.collector(r.id).await.unwrap().unwrap();
    let shown = got.display();
    assert_eq!(shown, "Ramesh  Kumar ****0912");
    assert!(shown.ends_with("****0912"));
    let digits: String = shown.chars().filter(char::is_ascii_digit).collect();
    assert_eq!(digits, "0912");
    assert_eq!(got.letter_ref, "AL-1");
    // A DO with no row reads as none.
    assert_eq!(
        s.collector(toolaah_types::DocId::new(r.id.get() + 1))
            .await
            .unwrap(),
        None
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn cr086_ac2_no_letter_blocks_and_writes_nothing() {
    let Some((db, issuer, _party, t)) = linked("cr086_noletter").await else {
        return;
    };
    let before = (db.snapshot().await, collector_rows(&db).await);
    let err = service(&db, issuer)
        .checks(&body(t, Some(presented()), None))
        .await
        .unwrap_err();
    assert_collector_mismatch(&err);
    let err = service(&db, issuer)
        .checks(&body(t, None, Some(letter())))
        .await
        .unwrap_err();
    assert_collector_mismatch(&err);
    assert_eq!((db.snapshot().await, collector_rows(&db).await), before);
    db.drop_schema().await;
}

/// A failed pack (the second DO on a linked invoice is the CR-082 conflict) rolls back its
/// collector row with the rest of the txn.
#[tokio::test]
async fn cr086_failed_pack_writes_no_collector() {
    let Some((db, issuer, _party, t)) = linked("cr086_conflict").await else {
        return;
    };
    let svc = service(&db, issuer);
    svc.pack(&ctx(), body(t, Some(presented()), Some(letter())))
        .await
        .unwrap();
    let before = (db.snapshot().await, collector_rows(&db).await);
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let mut nd = crate::store::new_do_for(t, "78", INVOICE_NO);
    nd.collector = Some(letter());
    let err = toolaah_do::issue::DoStore::insert_do(&s, &ctx(), nd)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict, "{err:?}");
    assert_eq!((db.snapshot().await, collector_rows(&db).await), before);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr086_ac5_never_picked_from_history() {
    let Some((db, issuer, party, t1)) = linked("cr086_history").await else {
        return;
    };
    let svc = service(&db, issuer);
    svc.pack(&ctx(), body(t1, Some(presented()), Some(letter())))
        .await
        .unwrap();
    assert_eq!(collector_rows(&db).await, 1);

    // A second DO for the same party, with no collector and no letter.
    let t2 = linked_trade(&db, party, "GST/26-27/78", "B2").await;
    let err = svc.checks(&body(t2, None, None)).await.unwrap_err();
    assert_collector_mismatch(&err);
    // With the same collector and letter it passes, so only rule 9 blocked above.
    svc.checks(&body(t2, Some(presented()), Some(letter())))
        .await
        .unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn cr086_ac6_last4_check_constraint() {
    let Some(db) = test_db("cr086_check").await else {
        return;
    };
    let doc = db.seed_doc("DO", "ISSUED").await;
    let insert = |last4: &'static str| {
        sqlx::query(
            "INSERT INTO do_collector (doc_id, collector_name, aadhaar_last4, letter_ref) \
             VALUES ($1, 'R', $2, 'AL-1')",
        )
        .bind(doc)
        .bind(last4)
        .execute(&db.pool)
    };
    for bad in ["12345", "12a4", "123", ""] {
        assert!(insert(bad).await.is_err(), "{bad:?} accepted");
    }
    assert_eq!(collector_rows(&db).await, 0);
    insert("0912").await.unwrap();
    // One row per DO.
    assert!(insert("0913").await.is_err());
    assert_eq!(collector_rows(&db).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr086_ac8_app_grants_select_insert_only() {
    let Some(db) = test_db("cr086_grants").await else {
        return;
    };
    let privs: (bool, bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT has_table_privilege('toolaah_app', 'do_collector', 'SELECT'), \
         has_table_privilege('toolaah_app', 'do_collector', 'INSERT'), \
         has_table_privilege('toolaah_app', 'do_collector', 'UPDATE'), \
         has_table_privilege('toolaah_app', 'do_collector', 'DELETE'), \
         has_table_privilege('toolaah_app', 'do_collector', 'TRUNCATE'), \
         has_table_privilege('toolaah_ro', 'do_collector', 'INSERT')",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(privs, (true, true, false, false, false, false));
    db.drop_schema().await;
}
