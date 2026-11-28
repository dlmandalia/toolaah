//! AT-FR-81-a: the 21:00 IST check flags a seeded bar, excess and mirror mismatch.

use toolaah_recon::nightly::Nightly;
use toolaah_types::Qty;

use crate::{FakeStore, block_on, excess, good_lot, mismatch, sheet_diff};

#[test]
fn nightly_at_fr_81_a() {
    // Clean state: nothing is flagged.
    let (store, calls) = FakeStore::new(
        vec![good_lot("LOT-A", 3), good_lot("LOT-B", 5)],
        vec![excess(1, 1, 10_000, 10_000), excess(1, 2, -500, -500)],
    );
    let nightly = Nightly::new(store, sheet_diff(Ok(0)));
    assert_eq!(block_on(nightly.nightly()), Ok(vec![]));
    assert_eq!((calls.lots(), calls.excess()), (1, 1));

    // Seeded state: a missing bar, an excess drift and one mirror diff.
    let mut missing_bar = good_lot("LOT-B", 5);
    missing_bar.bar_count = 4;
    missing_bar.bar_weight = Qty::from_e4(40_000);
    missing_bar.max_seq = Some(4);
    let (store, calls) = FakeStore::new(
        vec![good_lot("LOT-A", 3), missing_bar],
        vec![excess(1, 1, 10_000, 12_000), excess(1, 2, -500, -500)],
    );
    let nightly = Nightly::new(store, sheet_diff(Ok(1)));
    assert_eq!(
        block_on(nightly.nightly()),
        Ok(vec![
            mismatch(
                "bars_lots lot=LOT-B: recorded count=5 weight=50000; db count=4 weight=40000 seq=1..4"
            ),
            mismatch("excess legal_entity=1 commodity=1: ledger=10000 allocations=12000"),
            mismatch("sheet_mirror: 1 rows differ"),
        ])
    );
    assert_eq!((calls.lots(), calls.excess()), (1, 1));
}
