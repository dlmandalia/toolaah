//! `PgDoService` as `Arc<dyn DoService>` on the database: the port contract on main (the CR-082
//! linked cases are in `cr082.rs`).

use std::sync::Arc;

use toolaah_do::checks::INVOICE_UNLINKED;
use toolaah_do::pg::PgDoService;
use toolaah_ports::{DoCreate, DoService, DocRef, ErrorCode, Source, WriteCtx};
use toolaah_types::{DocId, TradeId, VaultId, Version};

use crate::adapters::{FakeAsks, FakeLedger, FakeSettings, FixedClock, PgTestDb};
use crate::harness::{TestDb, test_db};

fn service(db: &TestDb, issuer: Option<i64>, ledger: Arc<FakeLedger>) -> Arc<dyn DoService> {
    // `Arc<PgDoService>` coerces to `Arc<dyn DoService>`.
    Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        ledger,
        Arc::new(FakeAsks),
        Arc::new(FixedClock),
        Arc::new(FakeSettings::new(issuer)),
    ))
}

#[tokio::test]
async fn checks_priced_allotted_trade_blocks_at_invoice_unlinked() {
    let Some(db) = test_db("svc_checks").await else {
        return;
    };
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    db.seed_alloc(t, 300_000, "COMMITTED").await;
    let svc = service(&db, None, Arc::new(FakeLedger::default()));
    let err = svc
        .checks(&DoCreate::new(vec![TradeId::new(t)], VaultId::new(1)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(err.fields.len(), 1);
    assert_eq!(err.fields[0].rule, INVOICE_UNLINKED);
    db.drop_schema().await;
}

#[tokio::test]
async fn checks_unknown_trade_is_not_found() {
    let Some(db) = test_db("svc_checks_missing").await else {
        return;
    };
    let svc = service(&db, None, Arc::new(FakeLedger::default()));
    let err = svc
        .checks(&DoCreate::new(vec![TradeId::new(42)], VaultId::new(1)))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    db.drop_schema().await;
}

#[tokio::test]
async fn pack_is_blocked_and_writes_no_doc() {
    let Some(db) = test_db("svc_pack").await else {
        return;
    };
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    // CR-094: pack runs the checks first, so the trade needs an allotment to reach rule 6.
    db.seed_alloc(t, 300_000, "COMMITTED").await;
    let svc = service(&db, Some(issuer), Arc::new(FakeLedger::default()));
    let err = svc
        .pack(
            &WriteCtx::new(Source::Ui, "ui"),
            DoCreate::new(vec![TradeId::new(t)], VaultId::new(1)),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    // CR-082: no current invoice covers the trade; the reason is in the body.
    assert_eq!(err.fields.len(), 1);
    assert_eq!(err.fields[0].rule, INVOICE_UNLINKED);
    assert_eq!(db.counts().await, (0, 0, 0));
    db.drop_schema().await;
}

#[tokio::test]
async fn approve_draft_once_then_repeat_returns_same_ref() {
    let Some(db) = test_db("svc_approve").await else {
        return;
    };
    let draft = db.seed_doc("DO", "DRAFT").await;
    let ledger = Arc::new(FakeLedger::default());
    let svc = service(&db, None, ledger.clone());
    let mut ctx = WriteCtx::new(Source::Wa, "+919800000003");
    ctx.msg_id = Some("wamid.pg".into());
    let want = DocRef::new(DocId::new(draft), Version::new(2));
    assert_eq!(svc.approve(&ctx, DocId::new(draft)).await.unwrap(), want);
    assert_eq!(db.version_state(draft, 1).await, "ISSUED");
    assert_eq!(db.doc_versions().await, vec![(draft, 2)]);
    assert_eq!(ledger.appends.lock().unwrap().len(), 1);
    assert_eq!(svc.approve(&ctx, DocId::new(draft)).await.unwrap(), want);
    assert_eq!(ledger.appends.lock().unwrap().len(), 1);
    db.drop_schema().await;
}
