//! CR-103 (ADR-031 §1; AC-02): the DO series is `(linked invoice issuer, 'DO', FY of the pack
//! day)`, `doc.issuer_id` is the invoice issuer, Settings `default_issuer` is never read, and a
//! `-Rk` reissue stays in the series of the number it burns. Packs go through `PgDoService`
//! (`DoIssuer::pack`, the `PackTxn` path); reissues through `DoIssuer::reissue`.

use std::sync::Arc;

use toolaah_do::issue::{DoIssuer, DoStore, NumberState, PackTxn};
use toolaah_do::pg::{PgDoService, PgDoStore};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DocRef, IstDate, Source,
    WriteCtx,
};
use toolaah_types::{DocId, TradeId, VaultId, Version};

use crate::adapters::{DateClock, EventLedger, FakeAsks, FakeSettings, PgTestDb};
use crate::harness::{TestDb, test_db};

/// The seeded trade's allotted amount: (300000 x 9001500 + 5000) / 10000, so no amount warning.
const ALLOTTED: i64 = 270_045_000;

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn day(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

/// 2026-12-05, FY `2026-27`.
fn dec5() -> IstDate {
    day(2026, 12, 5)
}

/// A request for trade `t` that passes rule 9: matching collector and authority letter.
fn body(t: i64) -> DoCreate {
    let letter = AuthorityLetter::new(
        "Ramesh Kumar".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
        "AL-1".to_owned(),
    );
    let collector = Collector::new(
        "Ramesh Kumar".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
    );
    DoCreate::new(vec![TradeId::new(t)], VaultId::new(1))
        .with_collector(Some(collector), Some(letter))
}

/// The service on `today` with `settings`.
fn service(db: &TestDb, today: IstDate, settings: FakeSettings) -> Arc<dyn DoService> {
    Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        Arc::new(EventLedger::default()),
        Arc::new(FakeAsks),
        Arc::new(DateClock(today)),
        Arc::new(settings),
    ))
}

/// The store on `today` with `settings`.
fn store(db: &TestDb, today: IstDate, settings: FakeSettings) -> PgDoStore {
    PgDoStore::new(
        db.pool.clone(),
        Arc::new(settings),
        Arc::new(DateClock(today)),
        Arc::new(PgTestDb(db.pool.clone())),
        Arc::new(EventLedger::default()),
    )
}

/// Packs `t` on `today` with Settings `default_issuer` = `default_issuer`.
async fn pack(db: &TestDb, today: IstDate, default_issuer: Option<i64>, t: i64) -> DocRef {
    service(db, today, FakeSettings::new(default_issuer))
        .pack(&ctx(), body(t))
        .await
        .unwrap()
}

/// Reissues `doc` on `today` with Settings `default_issuer` = `default_issuer`.
async fn reissue(db: &TestDb, today: IstDate, default_issuer: Option<i64>, doc: DocRef) -> DocRef {
    DoIssuer::new(
        store(db, today, FakeSettings::new(default_issuer)),
        FakeSettings::new(default_issuer),
    )
    .reissue(&ctx(), doc.id, doc.version)
    .await
    .unwrap()
}

/// A priced trade with allotted bar `B<no>`/300000 and a current invoice `GST/26-27/<no>` of
/// `issuer` on its booking with that bar and `net_paise` [`ALLOTTED`]: every check passes and the
/// DO number is `<no>`. Returns the trade id.
async fn trade(db: &TestDb, issuer: i64, no: u32) -> i64 {
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    let bar_no = format!("B{no}-{issuer}");
    db.set_bar_no(bar, &bar_no).await;
    db.seed_issuer_invoice(
        issuer,
        &format!("GST/26-27/{no}"),
        party,
        Some(t),
        &format!(r#"{{"net_paise":{ALLOTTED}}}"#),
        &[(&bar_no, 300_000)],
    )
    .await;
    t
}

/// Every DO series row: `(id, issuer_id, fy)`, by id.
async fn series(db: &TestDb) -> Vec<(i64, i64, String)> {
    sqlx::query_as("SELECT id, issuer_id, fy FROM series WHERE kind = 'DO' ORDER BY id")
        .fetch_all(&db.pool)
        .await
        .unwrap()
}

/// `(series issuer, series fy, n, rev, state)` of every `do_number` of doc `doc`, by rev.
async fn numbers(db: &TestDb, doc: DocId) -> Vec<(i64, String, i32, i16, String)> {
    sqlx::query_as(
        "SELECT s.issuer_id, s.fy, dn.n, dn.rev, dn.state FROM do_number dn \
         JOIN series s ON s.id = dn.series_id JOIN doc_version dv ON dv.id = dn.doc_version_id \
         WHERE dv.doc_id = $1 ORDER BY dn.rev",
    )
    .bind(doc.get())
    .fetch_all(&db.pool)
    .await
    .unwrap()
}

/// `doc.issuer_id` of `doc`.
async fn doc_issuer(db: &TestDb, doc: DocId) -> i64 {
    sqlx::query_scalar("SELECT issuer_id FROM doc WHERE id = $1")
        .bind(doc.get())
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

/// `invoice.issuer_id` of the invoice linked to `doc`.
async fn invoice_issuer(db: &TestDb, doc: DocId) -> i64 {
    sqlx::query_scalar("SELECT issuer_id FROM invoice WHERE do_id = $1")
        .bind(doc.get())
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

/// A db with two issuers A and B.
async fn two_issuers(name: &str) -> Option<(TestDb, i64, i64)> {
    let db = test_db(name).await?;
    let a = db.seed_issuer().await;
    let b = db.seed_issuer().await;
    assert_ne!(a, b);
    Some((db, a, b))
}

fn issued(issuer: i64, fy: &str, n: i32, rev: i16) -> (i64, String, i32, i16, String) {
    (issuer, fy.to_owned(), n, rev, "ISSUED".to_owned())
}

fn burned(issuer: i64, fy: &str, n: i32, rev: i16) -> (i64, String, i32, i16, String) {
    (issuer, fy.to_owned(), n, rev, "BURNED".to_owned())
}

#[tokio::test]
async fn cr103_a_two_issuers_same_day_two_series() {
    let Some((db, a, b)) = two_issuers("cr103_a").await else {
        return;
    };
    let ta = trade(&db, a, 77).await;
    let tb = trade(&db, b, 78).await;
    let da = pack(&db, dec5(), Some(a), ta).await;
    let db_ = pack(&db, dec5(), Some(a), tb).await;

    let rows = series(&db).await;
    let keys: Vec<(i64, String)> = rows.iter().map(|r| (r.1, r.2.clone())).collect();
    assert_eq!(keys, [(a, "2026-27".to_owned()), (b, "2026-27".to_owned())]);
    assert_eq!(numbers(&db, da.id).await, [issued(a, "2026-27", 77, 0)]);
    assert_eq!(numbers(&db, db_.id).await, [issued(b, "2026-27", 78, 0)]);
    for (doc, issuer) in [(da.id, a), (db_.id, b)] {
        assert_eq!(doc_issuer(&db, doc).await, issuer);
        assert_eq!(invoice_issuer(&db, doc).await, issuer);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_b_same_issuer_same_fy_one_series() {
    let Some((db, a, _b)) = two_issuers("cr103_b").await else {
        return;
    };
    let t1 = trade(&db, a, 77).await;
    let t2 = trade(&db, a, 78).await;
    let d1 = pack(&db, dec5(), Some(a), t1).await;
    let d2 = pack(&db, day(2027, 3, 31), Some(a), t2).await;

    let rows = series(&db).await;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].1, rows[0].2.as_str()), (a, "2026-27"));
    let in_series: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM do_number WHERE series_id = $1 AND state = 'ISSUED'",
    )
    .bind(rows[0].0)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(in_series, 2);
    assert_eq!(numbers(&db, d1.id).await, [issued(a, "2026-27", 77, 0)]);
    assert_eq!(numbers(&db, d2.id).await, [issued(a, "2026-27", 78, 0)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_c_fy_rolls_on_1_april() {
    let Some((db, a, _b)) = two_issuers("cr103_c").await else {
        return;
    };
    let t1 = trade(&db, a, 77).await;
    let t2 = trade(&db, a, 78).await;
    let d1 = pack(&db, day(2027, 3, 31), Some(a), t1).await;
    let d2 = pack(&db, day(2027, 4, 1), Some(a), t2).await;

    let rows = series(&db).await;
    let keys: Vec<(i64, String)> = rows.iter().map(|r| (r.1, r.2.clone())).collect();
    assert_eq!(keys, [(a, "2026-27".to_owned()), (a, "2027-28".to_owned())]);
    assert_eq!(numbers(&db, d1.id).await, [issued(a, "2026-27", 77, 0)]);
    assert_eq!(numbers(&db, d2.id).await, [issued(a, "2027-28", 78, 0)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_d_default_issuer_is_ignored() {
    let Some((db, a, b)) = two_issuers("cr103_d").await else {
        return;
    };
    let t1 = trade(&db, a, 77).await;
    let t2 = trade(&db, a, 78).await;
    let d1 = pack(&db, dec5(), Some(b), t1).await;
    assert_eq!(doc_issuer(&db, d1.id).await, a);
    assert_eq!(numbers(&db, d1.id).await, [issued(a, "2026-27", 77, 0)]);
    let for_b: i64 = sqlx::query_scalar("SELECT count(*) FROM series WHERE issuer_id = $1")
        .bind(b)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(for_b, 0);

    // `default_issuer` unset, and then not an issuer id: both still pack in A's series.
    let d2 = pack(&db, dec5(), None, t2).await;
    assert_eq!(doc_issuer(&db, d2.id).await, a);
    assert_eq!(numbers(&db, d2.id).await, [issued(a, "2026-27", 78, 0)]);
    let t3 = trade(&db, a, 79).await;
    let d3 = service(
        &db,
        dec5(),
        FakeSettings::new(None).with("default_issuer", "\"x\""),
    )
    .pack(&ctx(), body(t3))
    .await
    .unwrap();
    assert_eq!(doc_issuer(&db, d3.id).await, a);
    assert_eq!(series(&db).await.len(), 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_e_reissue_after_fy_roll_stays_in_series() {
    let Some((db, a, _b)) = two_issuers("cr103_e").await else {
        return;
    };
    let t = trade(&db, a, 77).await;
    let d = pack(&db, day(2027, 3, 31), Some(a), t).await;
    let before = series(&db).await;
    let r = reissue(&db, day(2027, 4, 1), Some(a), d).await;
    assert_eq!(r, DocRef::new(d.id, Version::new(2)));

    assert_eq!(
        numbers(&db, d.id).await,
        [burned(a, "2026-27", 77, 0), issued(a, "2026-27", 77, 1)]
    );
    assert_eq!(series(&db).await, before);
    let next_fy: i64 = sqlx::query_scalar("SELECT count(*) FROM series WHERE fy = '2027-28'")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(next_fy, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_f_reissue_after_settings_change_stays_in_series() {
    let Some((db, a, b)) = two_issuers("cr103_f").await else {
        return;
    };
    let t = trade(&db, a, 77).await;
    let d = pack(&db, dec5(), Some(a), t).await;
    let before = series(&db).await;
    let r = reissue(&db, dec5(), Some(b), d).await;
    assert_eq!(r, DocRef::new(d.id, Version::new(2)));
    // Twice more, with `default_issuer` unset: still A's series.
    let r = reissue(&db, dec5(), None, r).await;

    assert_eq!(
        numbers(&db, d.id).await,
        [
            burned(a, "2026-27", 77, 0),
            burned(a, "2026-27", 77, 1),
            issued(a, "2026-27", 77, 2)
        ]
    );
    assert_eq!(r.version, Version::new(3));
    assert_eq!(series(&db).await, before);
    assert_eq!(doc_issuer(&db, d.id).await, a);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr103_g_number_state_is_per_issuer_series() {
    let Some((db, a, b)) = two_issuers("cr103_g").await else {
        return;
    };
    let ta = trade(&db, a, 77).await;
    let tb = trade(&db, b, 77).await;
    let da = pack(&db, dec5(), Some(a), ta).await;

    // `PackTxn::number_state`: 77 is used in A's series only.
    let s = store(&db, dec5(), FakeSettings::new(Some(a)));
    let mut txn = s.open_pack(&[TradeId::new(tb)]).await.unwrap();
    assert_eq!(txn.number_state("77").await.unwrap(), None);
    drop(txn);
    let mut txn = s.open_pack(&[TradeId::new(ta)]).await.unwrap();
    assert_eq!(
        txn.number_state("77").await.unwrap(),
        Some(NumberState::Issued)
    );
    drop(txn);

    // B's invoice derives 77 too, and packs.
    let db_ = pack(&db, dec5(), Some(a), tb).await;
    assert_eq!(numbers(&db, da.id).await, [issued(a, "2026-27", 77, 0)]);
    assert_eq!(numbers(&db, db_.id).await, [issued(b, "2026-27", 77, 0)]);

    // `DoStore::number_state`: each DO sees only its own series.
    let ra = reissue(&db, dec5(), Some(b), da).await;
    assert_eq!(
        s.number_state(ra.id, "77").await.unwrap(),
        Some(NumberState::Burned)
    );
    assert_eq!(
        s.number_state(db_.id, "77").await.unwrap(),
        Some(NumberState::Issued)
    );
    assert_eq!(
        s.number_state(ra.id, "77-R1").await.unwrap(),
        Some(NumberState::Issued)
    );
    assert_eq!(s.number_state(db_.id, "77-R1").await.unwrap(), None);
    assert_eq!(
        s.number_state(DocId::new(db_.id.get() + 100), "77")
            .await
            .unwrap(),
        None
    );
    // B's 77 reissues to its own 77-R1 although A already holds one.
    let rb = reissue(&db, dec5(), Some(a), db_).await;
    assert_eq!(
        numbers(&db, rb.id).await,
        [burned(b, "2026-27", 77, 0), issued(b, "2026-27", 77, 1)]
    );
    db.drop_schema().await;
}
