//! `Nightly::nightly` has the `Recon::nightly` signature: call order, keyset paging, the R7 lot rule.

use std::sync::Arc;

use async_trait::async_trait;
use mockall::Sequence;
use toolaah_ports::{Error, ErrorCode, Recon, ReconFlag, WriteCtx};
use toolaah_recon::nightly::{ExcessFigures, LotFigures, Nightly, NightlyStore, PAGE};
use toolaah_types::Qty;

use crate::{
    FakeStore, MockSheet, MockStore, block_on, excess, good_lot, key, mismatch, sheet_diff,
    sheet_no_writes,
};

/// The integrator's later `impl Recon`, in miniature: `nightly` delegates in one line.
struct JointRecon<S: NightlyStore> {
    nightly: Nightly<S>,
}

#[async_trait]
impl<S: NightlyStore> Recon for JointRecon<S> {
    async fn eod(&self, _ctx: &WriteCtx, _file: Vec<u8>) -> Result<Vec<ReconFlag>, Error> {
        Err(Error::new(ErrorCode::Internal, "eod is U1.42"))
    }

    async fn nightly(&self) -> Result<Vec<ReconFlag>, Error> {
        self.nightly.nightly().await
    }
}

fn lot_name(i: u32) -> String {
    format!("L{i:05}")
}

fn lots(from: u32, to: u32) -> Vec<LotFigures> {
    (from..=to).map(|i| good_lot(&lot_name(i), 2)).collect()
}

fn sheet_in_seq(seq: &mut Sequence, diff: u32) -> Arc<MockSheet> {
    let mut sheet = sheet_no_writes();
    sheet
        .expect_shadow_diff()
        .times(1)
        .in_sequence(seq)
        .return_once(move || Ok(diff));
    Arc::new(sheet)
}

#[test]
fn nightly_implements_port_against_mock() {
    let mut seq = Sequence::new();
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(vec![good_lot("LOT-A", 3)]));
    store
        .expect_excess_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(vec![excess(1, 1, 5, 5)]));
    let sheet = sheet_in_seq(&mut seq, 0);

    // Used as the port, through `Arc<dyn Recon>`.
    let recon: Arc<dyn Recon> = Arc::new(JointRecon {
        nightly: Nightly::new(store, sheet),
    });
    assert_eq!(block_on(recon.nightly()), Ok(vec![]));
    let ctx = WriteCtx::new(toolaah_ports::Source::System, "test");
    let eod = block_on(recon.eod(&ctx, vec![])).unwrap_err();
    assert_eq!(eod.code, ErrorCode::Internal);
}

#[test]
fn nightly_implements_port_against_mock_paging_page_plus_one() {
    let mut seq = Sequence::new();
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(lots(1, PAGE)));
    store
        .expect_lots_after()
        .withf(|after, limit| after.as_deref() == Some(lot_name(PAGE).as_str()) && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(lots(PAGE + 1, PAGE + 1)));
    store
        .expect_excess_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(vec![]));
    let sheet = sheet_in_seq(&mut seq, 0);

    assert_eq!(block_on(Nightly::new(store, sheet).nightly()), Ok(vec![]));
}

#[test]
fn nightly_implements_port_against_mock_paging_exact_pages() {
    let excess_rows: Vec<ExcessFigures> =
        (1..=i64::from(PAGE)).map(|c| excess(1, c, c, c)).collect();
    let last = key(1, i64::from(PAGE));

    let mut seq = Sequence::new();
    let mut store = MockStore::new();
    // 2 * PAGE lots: two full pages, then a third, empty call ends the loop.
    store
        .expect_lots_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(lots(1, PAGE)));
    store
        .expect_lots_after()
        .withf(|after, limit| after.as_deref() == Some(lot_name(PAGE).as_str()) && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(lots(PAGE + 1, 2 * PAGE)));
    store
        .expect_lots_after()
        .withf(|after, limit| {
            after.as_deref() == Some(lot_name(2 * PAGE).as_str()) && *limit == PAGE
        })
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(vec![]));
    // Exactly PAGE excess rows: a full page, then an empty call keyed on the last pair.
    store
        .expect_excess_after()
        .withf(|after, limit| after.is_none() && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .return_once(move |_, _| Ok(excess_rows));
    store
        .expect_excess_after()
        .withf(move |after, limit| *after == Some(last) && *limit == PAGE)
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(vec![]));
    let sheet = sheet_in_seq(&mut seq, 0);

    assert_eq!(block_on(Nightly::new(store, sheet).nightly()), Ok(vec![]));
}

#[test]
fn nightly_implements_port_against_mock_r7_branches() {
    let good = good_lot("A-GOOD", 5);
    let mut count_only = good_lot("B-COUNT", 5);
    count_only.recorded_count = 6;
    let mut weight_only = good_lot("C-WEIGHT", 5);
    weight_only.bar_weight = Qty::from_e4(49_999);
    let mut seq_gap = good_lot("D-GAP", 5);
    seq_gap.max_seq = Some(6);
    let mut seq_start = good_lot("E-START", 5);
    seq_start.min_seq = Some(2);
    seq_start.max_seq = Some(6);
    let mut zero_with_seq = good_lot("F-ZERO", 0);
    zero_with_seq.max_seq = Some(1);
    let mut no_bars = good_lot("G-NOBARS", 0);
    no_bars.recorded_count = 3;
    no_bars.recorded_weight = Qty::from_e4(30_000);
    let page = vec![
        good,
        count_only,
        weight_only,
        seq_gap,
        seq_start,
        zero_with_seq,
        no_bars,
    ];

    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .return_once(move |_, _| Ok(page));
    store
        .expect_excess_after()
        .times(1)
        .returning(|_, _| Ok(vec![]));

    assert_eq!(
        block_on(Nightly::new(store, sheet_diff(Ok(0))).nightly()),
        Ok(vec![
            mismatch(
                "bars_lots lot=B-COUNT: recorded count=6 weight=50000; db count=5 weight=50000 seq=1..5"
            ),
            mismatch(
                "bars_lots lot=C-WEIGHT: recorded count=5 weight=50000; db count=5 weight=49999 seq=1..5"
            ),
            mismatch(
                "bars_lots lot=D-GAP: recorded count=5 weight=50000; db count=5 weight=50000 seq=1..6"
            ),
            mismatch(
                "bars_lots lot=E-START: recorded count=5 weight=50000; db count=5 weight=50000 seq=2..6"
            ),
            mismatch(
                "bars_lots lot=F-ZERO: recorded count=0 weight=0; db count=0 weight=0 seq=-..1"
            ),
            mismatch(
                "bars_lots lot=G-NOBARS: recorded count=3 weight=30000; db count=0 weight=0 seq=-..-"
            ),
        ])
    );
}

#[test]
fn nightly_implements_port_against_mock_mismatch_does_not_stop_later_checks() {
    let mut bad = good_lot("LOT-X", 2);
    bad.bar_count = 1;
    bad.max_seq = Some(1);

    let mut seq = Sequence::new();
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .in_sequence(&mut seq)
        .return_once(move |_, _| Ok(vec![bad]));
    // Several failing pairs in one check keep store order.
    store
        .expect_excess_after()
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| {
            Ok(vec![
                excess(1, 1, 3, 4),
                excess(1, 2, 7, 7),
                excess(2, 1, -1, 0),
            ])
        });
    let sheet = sheet_in_seq(&mut seq, 7);

    assert_eq!(
        block_on(Nightly::new(store, sheet).nightly()),
        Ok(vec![
            mismatch(
                "bars_lots lot=LOT-X: recorded count=2 weight=20000; db count=1 weight=20000 seq=1..1"
            ),
            mismatch("excess legal_entity=1 commodity=1: ledger=3 allocations=4"),
            mismatch("excess legal_entity=2 commodity=1: ledger=-1 allocations=0"),
            mismatch("sheet_mirror: 7 rows differ"),
        ])
    );
}

#[test]
fn nightly_implements_port_against_mock_fake_store_pages() {
    // The fake pages the same data over PAGE + 1 rows; only the bad lot is flagged.
    let mut rows = lots(1, PAGE + 1);
    rows.reverse();
    let mut bad = good_lot(&lot_name(PAGE + 1), 2);
    bad.bar_weight = Qty::from_e4(1);
    rows[0] = bad;
    let (store, calls) = FakeStore::new(rows, vec![excess(3, 3, 1, 1)]);
    assert_eq!(
        block_on(Nightly::new(store, sheet_diff(Ok(0))).nightly()),
        Ok(vec![mismatch(&format!(
            "bars_lots lot={}: recorded count=2 weight=20000; db count=2 weight=1 seq=1..2",
            lot_name(PAGE + 1)
        ))])
    );
    assert_eq!((calls.lots(), calls.excess()), (2, 1));
}
