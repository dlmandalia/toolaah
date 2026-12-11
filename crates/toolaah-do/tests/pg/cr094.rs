//! CR-094 (ADR-030; AC-03, AC-15): pack locks the trades, re-reads the check facts and the terms on
//! its txn and runs the same `evaluate` as `checks`. A change committed between the preview and
//! pack (allotment, invoice, collector) makes pack return the preview's 2006 with no number, DO,
//! asset or event. Pack and the `-Rk` reissue each append one event carrying the request context.
//! The races are a second connection committing between the two calls; nothing waits on time.

use std::sync::Arc;

use sqlx::{Connection, PgConnection};
use toolaah_do::checks::{
    COLLECTOR_MISMATCH, INVOICE_AMOUNT_MISMATCH, INVOICE_BARS_MISMATCH, NO_ALLOTMENT,
};
use toolaah_do::issue::{DoIssuer, DoStore, Reissue};
use toolaah_do::pg::{DO_PACKED, DO_REISSUED, PgDoService, PgDoStore};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DocRef, Error, ErrorCode,
    Source, WriteCtx,
};
use toolaah_types::{TradeId, VaultId, Version};

use crate::adapters::{EventLedger, FakeAsks, FakeSettings, FixedClock, PgTestDb, ports};
use crate::harness::{TestDb, test_db};
use crate::store::{INVOICE_NO, snapshot_for};

/// The seeded trade's allotted amount: (300000 x 9001500 + 5000) / 10000, so no amount warning.
const ALLOTTED: i64 = 270_045_000;

/// toolaah-docs' invoice statements, read as text (no crate dependency).
const DOCS_SQL: &str = include_str!("../../../toolaah-docs/src/invoice/sql.rs");

/// The string literal of `pub const <name>: &str` in [`DOCS_SQL`].
fn docs_sql(name: &str) -> String {
    let head = format!("pub const {name}: &str =");
    let rest = &DOCS_SQL[DOCS_SQL.find(&head).unwrap() + head.len()..];
    let open = rest.find('"').unwrap() + 1;
    let close = rest.find("\";").unwrap();
    rest[open..close].to_owned()
}

fn letter() -> AuthorityLetter {
    AuthorityLetter::new(
        "Ramesh  Kumar".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
        "AL-1".to_owned(),
    )
}

fn collector(name: &str, last4: &str) -> Collector {
    Collector::new(name.to_owned(), AadhaarLast4::parse(last4).unwrap())
}

/// A request for trade `t` that passes rule 9: matching collector and authority letter.
fn body(t: i64) -> DoCreate {
    DoCreate::new(vec![TradeId::new(t)], VaultId::new(1))
        .with_collector(Some(collector(" ramesh kumar ", "0912")), Some(letter()))
}

/// The service over `db` and the ledger it appends through.
fn service(db: &TestDb, issuer: i64) -> (Arc<dyn DoService>, Arc<EventLedger>) {
    let ledger = Arc::new(EventLedger::default());
    let svc: Arc<dyn DoService> = Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        ledger.clone(),
        Arc::new(FakeAsks),
        Arc::new(FixedClock),
        Arc::new(FakeSettings::new(Some(issuer))),
    ));
    (svc, ledger)
}

/// Issuer, party and a priced trade with allotted bar `B1`/300000, and invoice [`INVOICE_NO`] on
/// its booking with bar `B1`/300000 and `net_paise` `net`: every check passes.
/// Returns `(db, issuer, party, trade, invoice)`.
async fn seeded(name: &str, net: i64) -> Option<(TestDb, i64, i64, i64, i64)> {
    let db = test_db(name).await?;
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    db.set_bar_no(bar, "B1").await;
    let inv = db
        .seed_invoice_bars(
            INVOICE_NO,
            party,
            Some(t),
            &format!(r#"{{"net_paise":{net}}}"#),
            &[("B1", 300_000)],
        )
        .await;
    Some((db, issuer, party, t, inv))
}

/// A second connection to the test schema, outside the pool the service uses.
async fn other(db: &TestDb) -> PgConnection {
    PgConnection::connect_with(&db.opts).await.unwrap()
}

/// `fields[]` as `(path, rule)` pairs.
fn fields(e: &Error) -> Vec<(String, String)> {
    e.fields
        .iter()
        .map(|f| (f.path.to_string(), f.rule.to_string()))
        .collect()
}

/// The pack error is the preview's: same code, field paths and rules (criterion 5).
fn assert_same(pack: &Error, preview: &Error) {
    assert_eq!(pack.code, preview.code, "{pack:?} vs {preview:?}");
    assert_eq!(fields(pack), fields(preview));
}

/// Nothing written: no doc, version, number, asset, chunk or event, and no append.
async fn assert_nothing(db: &TestDb, ledger: &EventLedger) {
    assert_eq!(db.pack_counts().await, (0, 0, 0, 0, 0, 0));
    assert!(ledger.appends.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cr094_race_allotment_changed_blocks_pack() {
    let Some((db, issuer, _party, t, _inv)) = seeded("cr094_alloc", ALLOTTED).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    assert_eq!(svc.checks(&body(t)).await, Ok(None));

    let mut c = other(&db).await;
    sqlx::query("UPDATE allocation SET state = 'REVERSED' WHERE trade_id = $1")
        .bind(t)
        .execute(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();

    let err = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), body(t))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(
        fields(&err),
        [("trade_ids".to_owned(), NO_ALLOTMENT.to_owned())]
    );
    assert_same(&err, &svc.checks(&body(t)).await.unwrap_err());
    assert_nothing(&db, &ledger).await;
    db.drop_schema().await;
}

#[tokio::test]
async fn cr094_race_invoice_superseded_blocks_pack() {
    let Some((db, issuer, party, t, old)) = seeded("cr094_supersede", ALLOTTED).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    assert_eq!(svc.checks(&body(t)).await, Ok(None));

    // A replacement on the same booking whose bar is not the allotted one, made current by the
    // toolaah-docs confirm CASes, all on the other connection.
    let mut c = other(&db).await;
    let new: i64 = sqlx::query_scalar(
        "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id, \
         payload) VALUES (1, 'GST/26-27/81', '2026-27', 'RECEIVED', false, $1, $2, $3::jsonb) \
         RETURNING id",
    )
    .bind(party)
    .bind(t)
    .bind(format!(r#"{{"net_paise":{ALLOTTED}}}"#))
    .fetch_one(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) VALUES ($1, 'B9', 300000)",
    )
    .bind(new)
    .execute(&mut c)
    .await
    .unwrap();
    let mut tx = c.begin().await.unwrap();
    let n1 = sqlx::query(sqlx::AssertSqlSafe(docs_sql("INVOICE_SUPERSEDE_OLD_CAS")))
        .bind(old)
        .bind(new)
        .bind(2_i32)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    let n2 = sqlx::query(sqlx::AssertSqlSafe(docs_sql("INVOICE_CURRENT_NEW_CAS")))
        .bind(new)
        .bind(old)
        .bind(old)
        .bind(1_i32)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    tx.commit().await.unwrap();
    assert_eq!((n1, n2), (1, 1));
    c.close().await.unwrap();

    let err = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), body(t))
        .await
        .unwrap_err();
    assert_eq!((err.code, err.code.num()), (ErrorCode::BlockedDo, 2006));
    assert_eq!(
        fields(&err),
        [("invoice.bars".to_owned(), INVOICE_BARS_MISMATCH.to_owned())]
    );
    assert_same(&err, &svc.checks(&body(t)).await.unwrap_err());
    assert_nothing(&db, &ledger).await;
    db.drop_schema().await;
}

#[tokio::test]
async fn cr094_race_collector_changed_blocks_pack() {
    let Some((db, issuer, _party, t, _inv)) = seeded("cr094_collector", ALLOTTED).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    assert_eq!(svc.checks(&body(t)).await, Ok(None));

    for changed in [
        collector("Suresh Kumar", "0912"),
        collector("Ramesh Kumar", "0913"),
    ] {
        let mut req = body(t);
        req.collector = Some(changed);
        let err = svc
            .pack(&WriteCtx::new(Source::Ui, "ui"), req.clone())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BlockedDo);
        assert_eq!(
            fields(&err),
            [("collector".to_owned(), COLLECTOR_MISMATCH.to_owned())]
        );
        let text = format!("{err:?}");
        assert!(!text.contains("0912") && !text.contains("0913"), "{text}");
        assert_same(&err, &svc.checks(&req).await.unwrap_err());
        assert_nothing(&db, &ledger).await;
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM do_collector")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(rows, 0);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn cr094_pack_appends_one_do_packed_event() {
    let Some((db, issuer, _party, t, inv)) = seeded("cr094_packed", ALLOTTED).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    let mut ctx = WriteCtx::new(Source::Wa, "+919800000003");
    ctx.msg_id = Some("wamid.cr094".into());
    let r = svc.pack(&ctx, body(t)).await.unwrap();
    assert_eq!(r.version, Version::INITIAL);

    let rows: Vec<(String, String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT actor, source::text, object_type, object_id::text, version::text, \
         after ->> 'kind', after ->> 'number' FROM event WHERE action = $1",
    )
    .bind(DO_PACKED)
    .fetch_all(&db.pool)
    .await
    .unwrap();
    let id = r.id.get().to_string();
    assert_eq!(
        rows,
        [(
            "+919800000003".to_owned(),
            "wa".to_owned(),
            "doc".to_owned(),
            id.clone(),
            "1".to_owned(),
            DO_PACKED.to_owned(),
            "77".to_owned()
        )]
    );
    // The rest of the payload: the doc, the linked invoice and the trades.
    let rest: (String, String, String) = sqlx::query_as(
        "SELECT after ->> 'doc_id', after ->> 'invoice_id', (after -> 'trade_ids')::text \
         FROM event WHERE action = $1",
    )
    .bind(DO_PACKED)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(rest, (id, inv.to_string(), format!("[{t}]")));
    {
        let appends = ledger.appends.lock().unwrap();
        assert_eq!(appends.len(), 1);
        assert_eq!(appends[0].msg_id.as_deref(), Some("wamid.cr094"));
        assert_eq!(appends[0].action, DO_PACKED);
    }
    let (events, assets, referenced): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM event), (SELECT count(*) FROM asset), \
         (SELECT count(*) FROM asset a JOIN doc_version v ON v.asset_sha256 = a.sha256)",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((events, assets, referenced), (1, 1, 1));
    db.drop_schema().await;
}

/// `PgDoStore` over `db` with its own [`EventLedger`].
fn store(db: &TestDb, issuer: i64) -> (PgDoStore, Arc<EventLedger>) {
    let (s, c) = ports(FakeSettings::new(Some(issuer)));
    let ledger = Arc::new(EventLedger::default());
    let store = PgDoStore::new(
        db.pool.clone(),
        s,
        c,
        Arc::new(PgTestDb(db.pool.clone())),
        ledger.clone(),
    );
    (store, ledger)
}

#[tokio::test]
async fn cr094_reissue_appends_one_do_reissued_event() {
    let Some((db, issuer, _party, t, _inv)) = seeded("cr094_reissued", ALLOTTED).await else {
        return;
    };
    let (svc, _) = service(&db, issuer);
    let r = svc
        .pack(&WriteCtx::new(Source::Wa, "+919800000003"), body(t))
        .await
        .unwrap();
    let (s, ledger) = store(&db, issuer);
    let issuer_logic = DoIssuer::new(s, FakeSettings::new(Some(issuer)));
    let mut ctx = WriteCtx::new(Source::Ui, "ui");
    ctx.msg_id = Some("ui-1".into());
    let r2 = issuer_logic.reissue(&ctx, r.id, r.version).await.unwrap();
    assert_eq!(r2, DocRef::new(r.id, Version::new(2)));

    let rows: Vec<(String, String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT actor, source::text, object_type, object_id::text, version::text, \
         after ->> 'burned', after ->> 'number' FROM event WHERE action = $1",
    )
    .bind(DO_REISSUED)
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [(
            "ui".to_owned(),
            "ui".to_owned(),
            "doc".to_owned(),
            r.id.get().to_string(),
            "2".to_owned(),
            "77".to_owned(),
            "77-R1".to_owned()
        )]
    );
    {
        let appends = ledger.appends.lock().unwrap();
        assert_eq!(appends.len(), 1);
        assert_eq!(appends[0].msg_id.as_deref(), Some("ui-1"));
    }
    assert_eq!(db.pack_counts().await.5, 2);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr094_blocked_pack_appends_no_event() {
    let Some((db, issuer, _party, t, _inv)) = seeded("cr094_noevent", ALLOTTED).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    // No collector and no letter: rule 9 blocks inside pack.
    let bare = DoCreate::new(vec![TradeId::new(t)], VaultId::new(1));
    let err = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), bare)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_nothing(&db, &ledger).await;

    // A store-level reissue at a stale version appends nothing either.
    let r = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), body(t))
        .await
        .unwrap();
    let (s, reissue_ledger) = store(&db, issuer);
    let ctx = WriteCtx::new(Source::Ui, "ui");
    s.reissue_do(
        &ctx,
        Reissue {
            doc: r,
            burned: "77".to_owned(),
            base_number: "77".to_owned(),
            revision: 1,
            number: "77-R1".to_owned(),
            snapshot: snapshot_for(t, INVOICE_NO),
        },
    )
    .await
    .unwrap();
    let err = s
        .reissue_do(
            &ctx,
            Reissue {
                doc: r,
                burned: "77-R1".to_owned(),
                base_number: "77".to_owned(),
                revision: 2,
                number: "77-R2".to_owned(),
                snapshot: snapshot_for(t, INVOICE_NO),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(reissue_ledger.appends.lock().unwrap().len(), 1);
    assert_eq!(db.pack_counts().await.5, 2);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr094_pack_with_warning_net_succeeds() {
    let Some((db, issuer, _party, t, _inv)) = seeded("cr094_warn", ALLOTTED + 101).await else {
        return;
    };
    let (svc, ledger) = service(&db, issuer);
    let warning = svc.checks(&body(t)).await.unwrap();
    assert_eq!(warning.map(|w| w.name), Some(INVOICE_AMOUNT_MISMATCH));
    let r = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), body(t))
        .await
        .unwrap();
    assert_eq!(r.version, Version::INITIAL);
    assert_eq!(db.counts().await, (1, 1, 1));
    let packed: i64 = sqlx::query_scalar("SELECT count(*) FROM event WHERE action = $1")
        .bind(DO_PACKED)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(packed, 1);
    assert_eq!(ledger.appends.lock().unwrap().len(), 1);
    db.drop_schema().await;
}
