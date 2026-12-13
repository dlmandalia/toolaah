//! CR-130 `ReconService` tests: the service held as `Arc<dyn Recon>` over a fake `UploadReader`,
//! fake `DayStore` and `NightlyStore`, and a mocked `Sheet`. `eod` and `nightly` return what `Eod`
//! and `Nightly` return, flags and errors unchanged (spec R8c).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_ports::{Error, ErrorCode, IstDate, Recon, ReconFlag, ReconKind, Source, WriteCtx};
use toolaah_recon::eod::{DayStore, DocKind, Eod, EodRow, EodUpload, UploadReader};
use toolaah_recon::nightly::{ExcessFigures, ExcessKey, LotFigures, Nightly, NightlyStore};
use toolaah_recon::service::ReconService;
use toolaah_types::{CommodityId, LegalEntityId, Money, Qty};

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

/// Runs a future that never waits; fake and mock futures are ready on the first poll.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

const DAY: IstDate = IstDate {
    year: 2026,
    month: 12,
    day: 13,
};

/// A reader returning a fixed upload or error.
#[derive(Clone)]
struct FakeReader(Result<EodUpload, Error>);

impl UploadReader for FakeReader {
    fn read(&self, _file: &[u8]) -> Result<EodUpload, Error> {
        self.0.clone()
    }
}

/// A day store returning fixed rows or an error.
#[derive(Clone)]
struct FakeDay(Result<Vec<EodRow>, Error>);

#[async_trait]
impl DayStore for FakeDay {
    async fn day_rows(&self, _day: IstDate) -> Result<Vec<EodRow>, Error> {
        self.0.clone()
    }
}

/// A nightly store returning one fixed page (shorter than `PAGE`) per method, or an error.
#[derive(Clone)]
struct FakeNightly {
    lots: Result<Vec<LotFigures>, Error>,
    excess: Result<Vec<ExcessFigures>, Error>,
}

#[async_trait]
impl NightlyStore for FakeNightly {
    async fn lots_after(&self, after: Option<&str>, _limit: u32) -> Result<Vec<LotFigures>, Error> {
        match after {
            None => self.lots.clone(),
            Some(_) => Ok(vec![]),
        }
    }

    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        _limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error> {
        match after {
            None => self.excess.clone(),
            Some(_) => Ok(vec![]),
        }
    }
}

fn sheet(diff: Result<u32, Error>) -> Arc<MockSheet> {
    let mut sheet = MockSheet::new();
    sheet.expect_mirror().never();
    sheet.expect_import().never();
    sheet.expect_rollback().never();
    sheet.expect_shadow_diff().returning(move || diff.clone());
    Arc::new(sheet)
}

fn row(kind: DocKind, number: &str, total: i64) -> EodRow {
    EodRow {
        kind,
        number: number.to_owned(),
        party: "Usha".to_owned(),
        qty: Qty::from_e4(10_000),
        date: DAY,
        lines: vec![],
        total: Money::from_paise(total),
    }
}

fn upload(rows: Vec<EodRow>) -> FakeReader {
    FakeReader(Ok(EodUpload { day: DAY, rows }))
}

/// Lot `L-GAP` has seq 1, 3: one bars_lots flag.
fn gap_lot() -> LotFigures {
    LotFigures {
        lot: "L-GAP".to_owned(),
        recorded_count: 2,
        recorded_weight: Qty::from_e4(20_000),
        bar_count: 2,
        bar_weight: Qty::from_e4(20_000),
        min_seq: Some(1),
        max_seq: Some(3),
    }
}

fn excess(le: i64, ledger: i64, allocations: i64) -> ExcessFigures {
    ExcessFigures {
        legal_entity_id: LegalEntityId::new(le),
        commodity_id: CommodityId::new(1),
        ledger_balance: Qty::from_e4(ledger),
        from_allocations: Qty::from_e4(allocations),
    }
}

fn clean_nightly() -> FakeNightly {
    FakeNightly {
        lots: Ok(vec![]),
        excess: Ok(vec![]),
    }
}

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn service(
    reader: FakeReader,
    day: FakeDay,
    nightly: FakeNightly,
    diff: Result<u32, Error>,
) -> Arc<dyn Recon> {
    Arc::new(ReconService::new(reader, day, nightly, sheet(diff)))
}

#[test]
fn service_eod_returns_eod_flags_as_port() {
    let reader = upload(vec![
        row(DocKind::Invoice, "INV-1", 10_000),
        row(DocKind::Do, "DO-9", 0),
    ]);
    let day = FakeDay(Ok(vec![
        row(DocKind::Invoice, "INV-1", 10_500),
        row(DocKind::Invoice, "INV-2", 100),
    ]));
    let expected = vec![
        ReconFlag::new(
            ReconKind::ValueDiff,
            "invoice INV-1: value diff total 105.00 -> 100.00",
        ),
        ReconFlag::new(ReconKind::Missing, "invoice INV-2: missing from upload"),
        ReconFlag::new(ReconKind::Extra, "DO DO-9: not in DB"),
    ];
    let direct = block_on(Eod::new(reader.clone(), day.clone()).eod(&ctx(), b"eod".to_vec()));
    assert_eq!(direct, Ok(expected.clone()));

    let recon = service(reader, day, clean_nightly(), Ok(0));
    assert_eq!(block_on(recon.eod(&ctx(), b"eod".to_vec())), Ok(expected));
}

#[test]
fn service_nightly_returns_nightly_flags_as_port() {
    let nightly = FakeNightly {
        lots: Ok(vec![gap_lot()]),
        excess: Ok(vec![excess(6, 5, 5), excess(7, 9, 4)]),
    };
    let expected = vec![
        ReconFlag::new(
            ReconKind::Mismatch,
            "bars_lots lot=L-GAP: recorded count=2 weight=20000; db count=2 weight=20000 seq=1..3",
        ),
        ReconFlag::new(
            ReconKind::Mismatch,
            "excess legal_entity=7 commodity=1: ledger=9 allocations=4",
        ),
        ReconFlag::new(ReconKind::Mismatch, "sheet_mirror: 2 rows differ"),
    ];
    let direct = block_on(Nightly::new(nightly.clone(), sheet(Ok(2))).nightly());
    assert_eq!(direct, Ok(expected.clone()));

    let recon = service(upload(vec![]), FakeDay(Ok(vec![])), nightly, Ok(2));
    assert_eq!(block_on(recon.nightly()), Ok(expected));
}

#[test]
fn service_passes_errors_through_unchanged() {
    let busy = Error::new(ErrorCode::Busy, "db: lock timeout");
    let internal = Error::new(ErrorCode::Internal, "db: query failed");

    // Day store error on eod.
    let recon = service(
        upload(vec![row(DocKind::Invoice, "INV-1", 1)]),
        FakeDay(Err(busy.clone())),
        clean_nightly(),
        Ok(0),
    );
    assert_eq!(
        block_on(recon.eod(&ctx(), b"eod".to_vec())),
        Err(busy.clone())
    );

    // Reader error on eod.
    let bad = Error::new(ErrorCode::Validation, "unreadable file");
    let recon = service(
        FakeReader(Err(bad.clone())),
        FakeDay(Ok(vec![])),
        clean_nightly(),
        Ok(0),
    );
    assert_eq!(block_on(recon.eod(&ctx(), b"eod".to_vec())), Err(bad));

    // Nightly store errors, each method.
    let recon = service(
        upload(vec![]),
        FakeDay(Ok(vec![])),
        FakeNightly {
            lots: Err(internal.clone()),
            excess: Ok(vec![]),
        },
        Ok(0),
    );
    assert_eq!(block_on(recon.nightly()), Err(internal.clone()));
    let recon = service(
        upload(vec![]),
        FakeDay(Ok(vec![])),
        FakeNightly {
            lots: Ok(vec![]),
            excess: Err(busy.clone()),
        },
        Ok(0),
    );
    assert_eq!(block_on(recon.nightly()), Err(busy));

    // Sheet error on nightly.
    let recon = service(
        upload(vec![]),
        FakeDay(Ok(vec![])),
        clean_nightly(),
        Err(internal.clone()),
    );
    assert_eq!(block_on(recon.nightly()), Err(internal));
}
