//! `PgDoStore`: every `DoStore` method's happy, conflict and empty paths.

use toolaah_do::issue::{DoStore, NewDo, NumberState, Reissue};
use toolaah_do::pg::PgDoStore;
use toolaah_ports::{DocRef, ErrorCode, Source, WriteCtx};
use toolaah_types::{DocId, TradeId, VaultId, Version};

use crate::adapters::{FakeSettings, link_ports, ports};
use crate::harness::{TestDb, test_db};

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// The linked invoice number every seeded trade's invoice carries (see [`seeded`]).
pub const INVOICE_NO: &str = "GST/26-27/77";

pub fn store(db: &TestDb, settings: FakeSettings) -> PgDoStore {
    let (s, c) = ports(settings);
    let (d, l) = link_ports(&db.pool);
    PgDoStore::new(db.pool.clone(), s, c, d, l)
}

fn snapshot(trade: i64) -> String {
    snapshot_for(trade, INVOICE_NO)
}

pub fn snapshot_for(trade: i64, invoice_no: &str) -> String {
    format!(
        "{{\"kind\":\"DO\",\"vault_id\":1,\"invoice_no\":\"{invoice_no}\",\"trades\":[{{\"trade_id\":{trade},\"rates\":\"r\",\"formula\":\"FIXED_MCX\",\"tax_config\":\"t\"}}]}}"
    )
}

fn new_do(trade: i64, number: &str) -> NewDo {
    new_do_for(trade, number, INVOICE_NO)
}

pub fn new_do_for(trade: i64, number: &str, invoice_no: &str) -> NewDo {
    NewDo {
        vault_id: VaultId::new(1),
        trade_ids: vec![TradeId::new(trade)],
        base_number: number.to_string(),
        number: number.to_string(),
        snapshot: snapshot_for(trade, invoice_no),
        collector: None,
    }
}

/// The edit `DoIssuer::reissue` would ask for after `cur` (revision `rev` -> `rev + 1`).
fn reissue(doc: DocRef, base: &str, rev: u32, snap: String) -> Reissue {
    let burned = if rev == 0 {
        base.to_string()
    } else {
        format!("{base}-R{rev}")
    };
    Reissue {
        doc,
        burned,
        base_number: base.to_string(),
        revision: rev + 1,
        number: format!("{base}-R{}", rev + 1),
        snapshot: snap,
    }
}

/// A test db with an issuer and one priced trade whose booking is invoice [`INVOICE_NO`] (CURRENT,
/// issued, unlinked), so `insert_do` links it (CR-082).
async fn seeded(name: &str) -> Option<(TestDb, i64, i64)> {
    let db = test_db(name).await?;
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let trade = db
        .seed_trade(party, "OPEN_PRICED", r#"{"gst_bp":300}"#)
        .await;
    db.seed_invoice(INVOICE_NO, party, Some(trade), r#"{"net_paise":0}"#)
        .await;
    Some((db, issuer, trade))
}

#[tokio::test]
async fn trade_terms_reads_rates_formula_and_tax() {
    let Some((db, issuer, trade)) = seeded("terms").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let t = s.trade_terms(TradeId::new(trade)).await.unwrap().unwrap();
    assert_eq!(t.formula, "FIXED_MCX");
    assert_eq!(t.tax_config, r#"{"gst_bp": 300}"#);
    let same: bool = sqlx::query_scalar(
        "SELECT $1::jsonb = jsonb_build_object('premium_paise', 1500, 'mcx_paise', 9000000, \
         'gst_incl_price_paise', null, 'spot_usd_oz_e4', null, 'spot_prem_usd_oz_e4', null, \
         'fx_usd_inr_e4', null, 'duty_inr_per_unit_paise', null)",
    )
    .bind(&t.rates)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert!(same, "rates = {}", t.rates);
    db.drop_schema().await;
}

#[tokio::test]
async fn trade_terms_none_for_unknown_or_void() {
    let Some((db, issuer, trade)) = seeded("terms_none").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    assert_eq!(s.trade_terms(TradeId::new(trade + 100)).await.unwrap(), None);
    db.void_trade(trade).await;
    assert_eq!(s.trade_terms(TradeId::new(trade)).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_invoice_no_reads_the_linked_number() {
    let Some((db, issuer, trade)) = seeded("invoice").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    assert_eq!(
        s.invoice_no(&[TradeId::new(trade)])
            .await
            .unwrap()
            .as_deref(),
        Some(INVOICE_NO)
    );
    let err = s
        .invoice_no(&[TradeId::new(trade + 100)])
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(err.fields[0].rule, toolaah_do::checks::INVOICE_UNLINKED);
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_do_writes_doc_version_number_and_asset() {
    let Some((db, issuer, trade)) = seeded("insert").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    assert_eq!(r.version, Version::new(1));
    let id = r.id.get();
    let (kind, iss, vault, number, cur): (String, i64, i64, String, i32) = sqlx::query_as(
        "SELECT kind, issuer_id, vault_id, number, current_ver FROM doc WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), iss, vault, number.as_str(), cur),
        ("DO", issuer, 1, "77", 1)
    );
    let (state, tver, same, sup): (String, i32, bool, Option<i32>) = sqlx::query_as(
        "SELECT state, template_ver, snapshot = $2::jsonb, supersedes_ver FROM doc_version \
         WHERE doc_id = $1 AND ver = 1",
    )
    .bind(id)
    .bind(snapshot(trade))
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((state.as_str(), tver, same, sup), ("ISSUED", 0, true, None));
    let (n, rev, nstate, fy, linked): (i32, i16, String, String, bool) = sqlx::query_as(
        "SELECT dn.n, dn.rev, dn.state, s.fy, dn.doc_version_id = dv.id FROM do_number dn \
         JOIN series s ON s.id = dn.series_id JOIN doc_version dv ON dv.doc_id = $1 AND dv.ver = 1 \
         WHERE s.issuer_id = $2 AND s.kind = 'DO'",
    )
    .bind(id)
    .bind(issuer)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        (n, rev, nstate.as_str(), fy.as_str(), linked),
        (77, 0, "ISSUED", "2026-27", true)
    );
    let (astate, chunks, mime, body): (String, i32, String, Vec<u8>) = sqlx::query_as(
        "SELECT a.state, a.chunks, a.mime, c.bytes FROM doc_version dv \
         JOIN asset a ON a.sha256 = dv.asset_sha256 \
         JOIN asset_chunk c ON c.sha256 = a.sha256 AND c.seq = 0 WHERE dv.doc_id = $1",
    )
    .bind(id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        (astate.as_str(), chunks, mime.as_str()),
        ("COMPLETE", 1, "application/json")
    );
    assert_eq!(body, snapshot(trade).into_bytes());
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_do_series_conflict_writes_nothing() {
    let Some((db, issuer, trade)) = seeded("insert_conflict").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    // A second trade on its own invoice, packed under the number already used.
    let party = db.seed_party().await;
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let inv2 = db.seed_invoice("GST/26-27/78", party, Some(t2), "{}").await;
    let before = db.snapshot().await;
    let err = s
        .insert_do(&ctx(), new_do_for(t2, "77", "GST/26-27/78"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    assert_eq!(err.detail, "DO number is already used");
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.invoice_link(inv2).await, (None, 2));
    assert_eq!(db.alerts().await, (0, 0, 0));
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_do_validation_without_issuer_or_bad_number() {
    let Some((db, issuer, trade)) = seeded("insert_validation").await else {
        return;
    };
    let before = db.snapshot().await;
    let s = store(&db, FakeSettings::new(Some(issuer)));
    for bad in ["DO-77", "077", "0", "77-R0", "77-R", "77-R01", "4294967296", ""] {
        let err = s.insert_do(&ctx(), new_do(trade, bad)).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{bad}");
    }
    let mut big = new_do(trade, "78");
    big.snapshot = format!("{{\"pad\":\"{}\"}}", "x".repeat(65536));
    let err = s.insert_do(&ctx(), big).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(before.0.0, 0);
    // CR-103: an unset `default_issuer` is not read; the DO is on the invoice's issuer.
    let unset = store(&db, FakeSettings::new(None));
    let r = unset.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    let iss: i64 = sqlx::query_scalar("SELECT issuer_id FROM doc WHERE id = $1")
        .bind(r.id.get())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(iss, issuer);
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_do_unknown_vault_is_not_found() {
    let Some((db, issuer, trade)) = seeded("insert_vault").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let before = db.snapshot().await;
    let mut d = new_do(trade, "77");
    d.vault_id = VaultId::new(999);
    let err = s.insert_do(&ctx(), d).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(err.detail, "vault not found");
    assert_eq!(db.snapshot().await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn reads_are_empty_then_follow_insert_and_reissue() {
    let Some((db, issuer, trade)) = seeded("reads").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    assert_eq!(s.current_do(DocId::new(1)).await.unwrap(), None);
    assert_eq!(
        s.issued_do_for_trade(TradeId::new(trade)).await.unwrap(),
        None
    );
    assert_eq!(s.number_state(DocId::new(1), "77").await.unwrap(), None);

    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    let cur = s.current_do(r.id).await.unwrap().unwrap();
    assert_eq!(cur.doc, r);
    assert_eq!((cur.base_number.as_str(), cur.revision), ("77", 0));
    let same: bool = sqlx::query_scalar("SELECT $1::jsonb = $2::jsonb")
        .bind(&cur.snapshot)
        .bind(snapshot(trade))
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(same);
    assert_eq!(
        s.issued_do_for_trade(TradeId::new(trade)).await.unwrap(),
        Some(r)
    );
    assert_eq!(
        s.issued_do_for_trade(TradeId::new(trade + 100))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        s.number_state(r.id, "77").await.unwrap(),
        Some(NumberState::Issued)
    );
    assert_eq!(s.number_state(r.id, "77-R1").await.unwrap(), None);
    assert_eq!(s.current_do(DocId::new(r.id.get() + 1)).await.unwrap(), None);

    let r2 = s
        .reissue_do(&ctx(), reissue(r, "77", 0, cur.snapshot.clone()))
        .await
        .unwrap();
    assert_eq!(
        s.number_state(r.id, "77").await.unwrap(),
        Some(NumberState::Burned)
    );
    assert_eq!(
        s.number_state(r.id, "77-R1").await.unwrap(),
        Some(NumberState::Issued)
    );
    let cur2 = s.current_do(r.id).await.unwrap().unwrap();
    assert_eq!(cur2.doc, r2);
    assert_eq!((cur2.base_number.as_str(), cur2.revision), ("77", 1));
    assert_eq!(
        s.issued_do_for_trade(TradeId::new(trade)).await.unwrap(),
        Some(r2)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn current_do_none_for_draft_or_other_kind() {
    let Some((db, issuer, _trade)) = seeded("current_none").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let draft = db.seed_doc("DO", "DRAFT").await;
    let proforma = db.seed_doc("PROFORMA", "ISSUED").await;
    assert_eq!(s.current_do(DocId::new(draft)).await.unwrap(), None);
    assert_eq!(s.current_do(DocId::new(proforma)).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn reissue_do_supersedes_burns_and_copies_snapshot() {
    let Some((db, issuer, trade)) = seeded("reissue").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    let r2 = s
        .reissue_do(&ctx(), reissue(r, "77", 0, snapshot(trade)))
        .await
        .unwrap();
    assert_eq!(r2, DocRef::new(r.id, Version::new(2)));
    let id = r.id.get();
    assert_eq!(db.version_state(id, 1).await, "SUPERSEDED");
    assert_eq!(db.version_state(id, 2).await, "ISSUED");
    let (sup, same): (Option<i32>, bool) = sqlx::query_as(
        "SELECT v2.supersedes_ver, v1.snapshot = v2.snapshot FROM doc_version v1 \
         JOIN doc_version v2 ON v2.doc_id = v1.doc_id AND v2.ver = 2 \
         WHERE v1.doc_id = $1 AND v1.ver = 1",
    )
    .bind(id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((sup, same), (Some(1), true));
    let rows: Vec<(i32, i16, String)> =
        sqlx::query_as("SELECT n, rev, state FROM do_number ORDER BY n, rev")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![(77, 0, "BURNED".to_string()), (77, 1, "ISSUED".to_string())]
    );
    let (number, cur): (String, i32) =
        sqlx::query_as("SELECT number, current_ver FROM doc WHERE id = $1")
            .bind(id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!((number.as_str(), cur), ("77-R1", 2));

    let before = db.snapshot().await;
    let err = s
        .reissue_do(&ctx(), reissue(r, "77", 0, snapshot(trade)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(db.snapshot().await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn reissue_do_version_stale_writes_nothing() {
    let Some((db, issuer, trade)) = seeded("reissue_stale").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    let before = db.snapshot().await;
    let stale = DocRef::new(r.id, Version::new(5));
    let err = s
        .reissue_do(&ctx(), reissue(stale, "77", 0, snapshot(trade)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.version_state(r.id.get(), 1).await, "ISSUED");
    db.drop_schema().await;
}

#[tokio::test]
async fn reissue_do_series_conflict_when_next_number_exists() {
    let Some((db, issuer, trade)) = seeded("reissue_conflict").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    sqlx::query(
        "INSERT INTO do_number (series_id, n, rev, state) \
         SELECT series_id, 77, 1, 'BURNED' FROM do_number WHERE n = 77",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let before = db.snapshot().await;
    let err = s
        .reissue_do(&ctx(), reissue(r, "77", 0, snapshot(trade)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.version_state(r.id.get(), 1).await, "ISSUED");
    assert_eq!(
        s.number_state(r.id, "77").await.unwrap(),
        Some(NumberState::Issued)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn reissue_do_series_conflict_when_burned_number_is_not_issued() {
    let Some((db, issuer, trade)) = seeded("reissue_burn").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r = s.insert_do(&ctx(), new_do(trade, "77")).await.unwrap();
    let before = db.snapshot().await;
    let mut re = reissue(r, "77", 0, snapshot(trade));
    re.burned = "78".to_string();
    let err = s.reissue_do(&ctx(), re).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    assert_eq!(db.snapshot().await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn reissue_do_unknown_doc_is_not_found() {
    let Some((db, issuer, trade)) = seeded("reissue_missing").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let before = db.snapshot().await;
    let missing = DocRef::new(DocId::new(42), Version::new(1));
    let err = s
        .reissue_do(&ctx(), reissue(missing, "77", 0, snapshot(trade)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(db.snapshot().await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn sql_injection_text_round_trips_as_data() {
    let Some(db) = test_db("inject").await else {
        return;
    };
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let evil = "'; DROP TABLE doc; --";
    let tax = format!("{{\"note\":\"{evil}\"}}");
    let trade = db.seed_trade(party, "OPEN_PRICED", &tax).await;
    db.seed_invoice(INVOICE_NO, party, Some(trade), "{}").await;
    let s = store(
        &db,
        FakeSettings::new(Some(issuer)).with("do.number.format", &format!("\"{evil}\"")),
    );
    let t = s.trade_terms(TradeId::new(trade)).await.unwrap().unwrap();
    assert_eq!(t.tax_config, format!("{{\"note\": \"{evil}\"}}"));
    let mut d = new_do(trade, "77");
    d.snapshot = format!(
        "{{\"invoice_no\":\"{INVOICE_NO}\",\"trades\":[{{\"trade_id\":{trade}}}],\"note\":\"{evil}\"}}"
    );
    let r = s.insert_do(&ctx(), d).await.unwrap();
    let cur = s.current_do(r.id).await.unwrap().unwrap();
    assert!(cur.snapshot.contains(evil));
    // CR-103: `default_issuer` is not read, so the evil value has no effect; the second DO (its
    // own trade and invoice) lands in the invoice issuer's series.
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    db.seed_invoice("GST/26-27/78", party, Some(t2), "{}").await;
    let evil_issuer = store(&db, FakeSettings::new(None).with("default_issuer", evil));
    let r2 = evil_issuer
        .insert_do(&ctx(), new_do_for(t2, "78", "GST/26-27/78"))
        .await
        .unwrap();
    let iss: i64 = sqlx::query_scalar(
        "SELECT s.issuer_id FROM do_number dn JOIN series s ON s.id = dn.series_id \
         JOIN doc_version dv ON dv.id = dn.doc_version_id WHERE dv.doc_id = $1",
    )
    .bind(r2.id.get())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(iss, issuer);
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('doc') IS NOT NULL")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(exists);
    assert_eq!(db.counts().await.0, 2);
    db.drop_schema().await;
}
