//! The CR-036 stamp through `Committer` equals the commodity at commit, and a later commodity
//! change does not flip a committed row's peti/gold answer (M4, G7 5).

use toolaah_alloc::commit::RunSnapshot;
use toolaah_alloc::package_qty_stamp::PackageKind;
use toolaah_ports::Plan;
use toolaah_types::Qty;

use crate::PACKAGE_25KG;
use crate::support::{
    FakeDb, GOLD, GOLD_PACKAGE, SILVER, ctx, gold_plan, gold_snapshot, plan, run, silver_plan,
    snapshot, trade, with_commodity_package,
};

/// Commits `solved` over `snap` on `db`.
async fn commit_on(db: &FakeDb, snap: RunSnapshot, solved: Plan) {
    let out = db
        .conn(snap)
        .committer(Ok(solved.clone()))
        .commit(&ctx(), run(2))
        .await
        .unwrap();
    assert_eq!(out, solved);
}

/// Each committed row's `(bar, stored package_qty)`, by bar.
fn stored(db: &FakeDb) -> Vec<(i64, Option<Qty>)> {
    let mut rows: Vec<(i64, Option<Qty>)> = db
        .committed()
        .allocations
        .iter()
        .map(|a| (a.bar_id.get(), a.package_qty))
        .collect();
    rows.sort_unstable_by_key(|r| r.0);
    rows
}

fn kinds(rows: &[(i64, Option<Qty>)]) -> Vec<PackageKind> {
    rows.iter().map(|r| PackageKind::from_stamp(r.1)).collect()
}

/// Silver bars 101, 102 on trade 11 with a 25 kg commodity package.
fn silver_25kg() -> RunSnapshot {
    snapshot(
        &[trade(11, 501)],
        &[
            (101, 250_100, SILVER, PACKAGE_25KG),
            (102, 250_200, SILVER, PACKAGE_25KG),
        ],
        &[],
    )
}

/// Gold bars 201, 202 on trade 21; the gold seed commodity has no package.
fn gold_seed() -> RunSnapshot {
    with_commodity_package(gold_snapshot(), None)
}

#[tokio::test]
async fn package_qty_stamp_equals_silver_commodity_at_commit() {
    let db = FakeDb::new(&silver_25kg());
    commit_on(&db, silver_25kg(), silver_plan()).await;
    let rows = stored(&db);
    let stamp = Some(PACKAGE_25KG);
    assert_eq!(rows, vec![(101, stamp), (102, stamp)]);
    let peti = PackageKind::Peti(PACKAGE_25KG);
    assert_eq!(kinds(&rows), vec![peti, peti]);
}

#[tokio::test]
async fn package_qty_stamp_equals_gold_commodity_at_commit() {
    let db = FakeDb::new(&gold_seed());
    commit_on(&db, gold_seed(), gold_plan()).await;
    let rows = stored(&db);
    assert_eq!(rows, vec![(201, None), (202, None)]);
    assert_eq!(kinds(&rows), vec![PackageKind::Gold, PackageKind::Gold]);
}

#[tokio::test]
async fn package_qty_stamp_silver_commodity_change_does_not_flip() {
    let db = FakeDb::new(&silver_25kg());
    commit_on(&db, silver_25kg(), silver_plan()).await;
    let before = stored(&db);
    let kinds_before = kinds(&before);

    // Settings turn silver into a no-peti commodity; a later run commits bars 103, 104.
    let changed = with_commodity_package(
        snapshot(
            &[trade(11, 501)],
            &[
                (103, 250_100, SILVER, PACKAGE_25KG),
                (104, 250_200, SILVER, PACKAGE_25KG),
            ],
            &[],
        ),
        None,
    );
    commit_on(&db, changed, plan(&[(103, 11, false), (104, 11, false)])).await;

    let after = stored(&db);
    assert_eq!(&after[..2], &before[..], "committed stamps unchanged");
    assert_eq!(kinds(&after[..2]), kinds_before, "peti answer unchanged");
    assert_eq!(
        &after[2..],
        &[(103, None), (104, None)],
        "new rows take the new value"
    );
}

#[tokio::test]
async fn package_qty_stamp_gold_commodity_change_does_not_flip() {
    let db = FakeDb::new(&gold_seed());
    commit_on(&db, gold_seed(), gold_plan()).await;
    let before = stored(&db);
    let kinds_before = kinds(&before);

    // Settings give gold a package; a later run commits bars 203, 204.
    let changed = with_commodity_package(
        snapshot(
            &[trade(21, 502)],
            &[
                (203, 10_000_150, GOLD, GOLD_PACKAGE),
                (204, 9_999_875, GOLD, GOLD_PACKAGE),
            ],
            &[],
        ),
        Some(PACKAGE_25KG),
    );
    commit_on(&db, changed, plan(&[(203, 21, false), (204, 21, false)])).await;

    let after = stored(&db);
    assert_eq!(&after[..2], &before[..], "committed stamps unchanged");
    assert_eq!(kinds(&after[..2]), kinds_before, "gold answer unchanged");
    let stamp = Some(PACKAGE_25KG);
    assert_eq!(&after[2..], &[(203, stamp), (204, stamp)]);
}
