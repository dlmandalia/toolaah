//! `Eod::eod` has the `Recon::eod` shape: merge order, field and value checks, store day, delegation.

use std::sync::Arc;

use async_trait::async_trait;
use mockall::predicate::eq;
use toolaah_ports::{Error, ErrorCode, IstDate, Recon, ReconFlag, ReconKind, WriteCtx};
use toolaah_recon::eod::{DayStore, Eod, EodUpload, UploadReader};
use toolaah_types::Qty;

use crate::{DAY, FakeReader, FakeStore, MockStore, block_on, ctx, dor, file, flag, inv, run};

const OTHER_DAY: IstDate = IstDate {
    year: 2026,
    month: 11,
    day: 26,
};

/// A test-local joint impl: `eod` delegates in one line, `nightly` is not this unit's.
struct Joint<R: UploadReader, S: DayStore> {
    eod: Eod<R, S>,
}

#[async_trait]
impl<R: UploadReader, S: DayStore> Recon for Joint<R, S> {
    async fn eod(&self, ctx: &WriteCtx, file: Vec<u8>) -> Result<Vec<ReconFlag>, Error> {
        self.eod.eod(ctx, file).await
    }

    async fn nightly(&self) -> Result<Vec<ReconFlag>, Error> {
        Err(Error::new(ErrorCode::Internal, "nightly is U1.43"))
    }
}

#[test]
fn eod_implements_port_against_mock() {
    // Clean day: same rows in a different order give no flags.
    let rows = vec![
        inv("INV-1", "Usha", &[10_000], 10_000),
        dor("DO-1", "Usha", &[], 0),
    ];
    let mut reversed = rows.clone();
    reversed.reverse();
    assert_eq!(run(reversed, rows).unwrap(), vec![]);

    // Mixed kinds: an invoice and a DO with the same number never match; invoices come first.
    let db = vec![
        dor("D-1", "Usha", &[], 0),
        inv("100", "Usha", &[5_000], 5_000),
        dor("050", "Usha", &[], 0),
        inv("200", "Usha", &[5_000], 5_000),
    ];
    let upload = vec![
        dor("100", "Usha", &[5_000], 5_000),
        inv("100", "Usha", &[5_000], 5_000),
        dor("D-1", "Usha", &[], 0),
    ];
    assert_eq!(
        run(upload, db).unwrap(),
        vec![
            flag(ReconKind::Missing, "invoice 200: missing from upload"),
            flag(ReconKind::Missing, "DO 050: missing from upload"),
            flag(ReconKind::Extra, "DO 100: not in DB"),
        ]
    );

    // Unsorted input on both sides: numbers compare byte-wise, and two runs give the same Vec.
    let db = vec![
        inv("inv-a", "Asha", &[1_000], 1_000),
        dor("9", "Usha", &[2_000], 2_000),
        inv("INV-Z", "Zoya", &[3_000], 3_000),
        dor("10", "Usha", &[4_000], 4_000),
        inv("INV-M", "Mira", &[5_000], 5_000),
    ];
    let upload = vec![
        dor("10", "Usha", &[4_500], 4_000),
        inv("INV-M", "Mira", &[5_000], 5_000),
        dor("11", "Usha", &[1], 1),
        inv("inv-a", "Asha K", &[1_000], 1_000),
        inv("INV-Z", "Zoya", &[3_000], 3_000),
    ];
    let expected = vec![
        flag(ReconKind::Altered, "invoice inv-a: altered party"),
        flag(
            ReconKind::ValueDiff,
            "DO 10: value diff line 1 40.00 -> 45.00",
        ),
        flag(ReconKind::Extra, "DO 11: not in DB"),
        flag(ReconKind::Missing, "DO 9: missing from upload"),
    ];
    assert_eq!(run(upload.clone(), db.clone()).unwrap(), expected);
    assert_eq!(run(upload, db).unwrap(), expected);

    // Every Altered field at once gives one flag naming them in order.
    let db_row = inv("INV-F", "Usha", &[10_000, 20_000], 30_000);
    let mut up_row = inv("INV-F", "Usha Gold", &[10_000], 30_000);
    up_row.qty = Qty::from_e4(20_000);
    up_row.date = OTHER_DAY;
    assert_eq!(
        run(vec![up_row], vec![db_row]).unwrap(),
        vec![flag(
            ReconKind::Altered,
            "invoice INV-F: altered party, qty, date, lines"
        )]
    );

    // Altered and ValueDiff on one pair: two flags, Altered first.
    assert_eq!(
        run(
            vec![dor("DO-7", "Ravi", &[10_500], 10_000)],
            vec![dor("DO-7", "Usha", &[10_000], 10_000)],
        )
        .unwrap(),
        vec![
            flag(ReconKind::Altered, "DO DO-7: altered party"),
            flag(
                ReconKind::ValueDiff,
                "DO DO-7: value diff line 1 100.00 -> 105.00"
            ),
        ]
    );

    // Several lines over Rs 1 plus the total: one ValueDiff listing each, negatives signed.
    assert_eq!(
        run(
            vec![inv(
                "INV-L",
                "Usha",
                &[10_200, 20_000, 29_000, -200],
                60_300
            )],
            vec![inv("INV-L", "Usha", &[10_000, 20_000, 30_000, -50], 60_000)],
        )
        .unwrap(),
        vec![flag(
            ReconKind::ValueDiff,
            "invoice INV-L: value diff line 1 100.00 -> 102.00; line 3 300.00 -> 290.00; \
             line 4 -0.50 -> -2.00; total 600.00 -> 603.00"
        )]
    );

    // The store is asked once, for the upload's day (not the clock's).
    let (reader, reads) = FakeReader::new(Ok(EodUpload {
        day: OTHER_DAY,
        rows: vec![inv("INV-1", "Usha", &[100], 100)],
    }));
    let mut store = MockStore::new();
    store
        .expect_day_rows()
        .with(eq(OTHER_DAY))
        .times(1)
        .returning(|_| Ok(vec![inv("INV-1", "Usha", &[100], 100)]));
    let eod = Eod::new(reader, store);
    assert_eq!(block_on(eod.eod(&ctx(), file())).unwrap(), vec![]);
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);

    let (reader, _) = FakeReader::rows(vec![inv("INV-1", "Usha", &[100], 100)]);
    let store = FakeStore::default();
    let eod = Eod::new(reader, store.clone());
    assert_eq!(
        block_on(eod.eod(&ctx(), file())).unwrap(),
        vec![flag(ReconKind::Extra, "invoice INV-1: not in DB")]
    );
    assert_eq!(store.asked(), vec![DAY]);

    // Delegation: a joint impl over `Eod` fits `Arc<dyn Recon>`.
    let (reader, _) = FakeReader::rows(vec![inv("INV-2", "Usha", &[100], 100)]);
    let recon: Arc<dyn Recon> = Arc::new(Joint {
        eod: Eod::new(reader, FakeStore::day(vec![])),
    });
    assert_eq!(
        block_on(recon.eod(&ctx(), file())).unwrap(),
        vec![flag(ReconKind::Extra, "invoice INV-2: not in DB")]
    );
    assert_eq!(
        block_on(recon.nightly()).unwrap_err().code,
        ErrorCode::Internal
    );
}
