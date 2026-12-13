//! `ReconService::with_pg` held as `Arc<dyn Recon>` over the seeded DB (spec R8d): `nightly` gives
//! exactly the seq-gap and the excess-mismatch flags, `eod` checks a file against the seeded day.

use std::sync::Arc;

use async_trait::async_trait;
use mockall::mock;
use toolaah_ports::{Error, Recon, ReconFlag, ReconKind, Source, WriteCtx};
use toolaah_recon::eod::{EodUpload, UploadReader};
use toolaah_recon::pg::PgRecon;

use crate::day::expected_day;
use crate::harness::{DAY, test_db};

// toolaah-recon does not enable `toolaah-ports/mock`, so the Sheet mock is declared locally.
mock! {
    pub Sheet {}

    #[async_trait]
    impl toolaah_ports::Sheet for Sheet {
        async fn mirror(&self, payload: String) -> Result<(), Error>;
        async fn import(&self, ctx: &WriteCtx) -> Result<(), Error>;
        async fn shadow_diff(&self) -> Result<u32, Error>;
        async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error>;
    }
}

/// A reader returning the fixed upload (no real `UploadReader` exists: CR-130 defects row 1).
struct FakeReader(EodUpload);

impl UploadReader for FakeReader {
    fn read(&self, _file: &[u8]) -> Result<EodUpload, Error> {
        Ok(self.0.clone())
    }
}

fn sheet_zero() -> Arc<MockSheet> {
    let mut sheet = MockSheet::new();
    sheet.expect_mirror().never();
    sheet.expect_import().never();
    sheet.expect_rollback().never();
    sheet.expect_shadow_diff().returning(|| Ok(0));
    Arc::new(sheet)
}

#[tokio::test]
async fn r8d_with_pg_as_port_nightly_and_eod() {
    let Some(db) = test_db("port").await else {
        return;
    };
    let s = db.seed_nightly().await;
    db.seed_day().await;

    // The file lists every DB row but DO-2.
    let mut rows = expected_day();
    rows.retain(|r| r.number != "DO-2");
    let reader = FakeReader(EodUpload { day: DAY, rows });
    let recon: Arc<dyn Recon> = Arc::new(PgRecon::with_pg(db.pool.clone(), sheet_zero(), reader));

    assert_eq!(
        recon.nightly().await.unwrap(),
        vec![
            ReconFlag::new(
                ReconKind::Mismatch,
                "bars_lots lot=Z-GAP: recorded count=2 weight=602000; db count=2 weight=602000 \
                 seq=1..3",
            ),
            ReconFlag::new(
                ReconKind::Mismatch,
                format!(
                    "excess legal_entity={} commodity=1: ledger=700 allocations=500",
                    s.le_c
                ),
            ),
        ]
    );

    let ctx = WriteCtx::new(Source::Ui, "ui");
    assert_eq!(
        recon.eod(&ctx, b"eod".to_vec()).await.unwrap(),
        vec![ReconFlag::new(
            ReconKind::Missing,
            "DO DO-2: missing from upload"
        )]
    );
    db.drop_schema().await;
}
