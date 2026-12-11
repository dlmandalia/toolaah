//! CR-036: every new allocation row carries `package_qty` stamped at commit from
//! `BarMeta::commodity_package_qty` (04-lld/11-delta-v057-data.md §1).

use toolaah_alloc::commit::RunSnapshot;
use toolaah_ports::{ErrorCode, Plan};
use toolaah_types::{BarId, Qty};

use crate::support::{
    FakeDb, GOLD, SILVER, SILVER_PACKAGE, ctx, gold_plan, gold_snapshot, plan, run, silver_plan,
    silver_snapshot, snapshot, trade, with_commodity_package,
};

/// A 25 kg package at 1e-4 kg.
const PACKAGE_25KG: Qty = Qty::from_e4(250_000);

/// Commits `solved` over `snap` on `db` and returns the stamp of each committed row by bar.
async fn commit_on(db: &FakeDb, snap: RunSnapshot, solved: Plan) -> Vec<(i64, Option<Qty>)> {
    let conn = db.conn(snap);
    let out = conn
        .committer(Ok(solved.clone()))
        .commit(&ctx(), run(2))
        .await
        .unwrap();
    assert_eq!(out, solved);
    stamps(db)
}

fn stamps(db: &FakeDb) -> Vec<(i64, Option<Qty>)> {
    let mut rows: Vec<(i64, Option<Qty>)> = db
        .committed()
        .allocations
        .iter()
        .map(|a| (a.bar_id.get(), a.package_qty))
        .collect();
    rows.sort_unstable_by_key(|r| r.0);
    rows
}

#[tokio::test]
async fn commit_stamps_silver_package() {
    let snap = silver_snapshot();
    let db = FakeDb::new(&snap);
    let rows = commit_on(&db, snap, silver_plan()).await;
    let package = Some(Qty::from_e4(300_000));
    assert_eq!(rows, vec![(101, package), (102, package)]);
}

#[tokio::test]
async fn commit_stamps_null_package() {
    // Gold seed: `commodity.package_qty` is NULL; the excess still uses `BarMeta::package_qty`.
    let snap = with_commodity_package(gold_snapshot(), None);
    let db = FakeDb::new(&snap);
    let rows = commit_on(&db, snap, gold_plan()).await;
    assert_eq!(rows, vec![(201, None), (202, None)]);
    let committed = db.committed();
    let mut excess: Vec<_> = committed
        .excess
        .iter()
        .map(|e| (e.alloc_id, e.qty_delta.e4(), e.commodity_id))
        .collect();
    excess.sort_unstable_by_key(|e| e.0);
    let deltas: Vec<_> = excess.iter().map(|e| (e.1, e.2)).collect();
    assert_eq!(deltas, vec![(150, GOLD), (-125, GOLD)]);
}

#[tokio::test]
async fn commit_stamps_non_default_package() {
    let snap = snapshot(
        &[trade(11, 501)],
        &[
            (101, 250_100, SILVER, PACKAGE_25KG),
            (102, 250_200, SILVER, PACKAGE_25KG),
        ],
        &[],
    );
    let db = FakeDb::new(&snap);
    let rows = commit_on(&db, snap, silver_plan()).await;
    assert_eq!(
        rows,
        vec![(101, Some(PACKAGE_25KG)), (102, Some(PACKAGE_25KG))]
    );
}

#[tokio::test]
async fn commit_stamp_survives_package_change() {
    // Run 1 at 30 kg on bars 101, 102; then the commodity package becomes 25 kg and run 2
    // commits bars 103, 104 on the same database. Run 1's rows keep their stamp.
    let first = silver_snapshot();
    let db = FakeDb::new(&first);
    let after_first = commit_on(&db, first, silver_plan()).await;
    let old = Some(SILVER_PACKAGE);
    assert_eq!(after_first, vec![(101, old), (102, old)]);

    let second = snapshot(
        &[trade(11, 501)],
        &[
            (103, 250_100, SILVER, PACKAGE_25KG),
            (104, 250_200, SILVER, PACKAGE_25KG),
        ],
        &[],
    );
    let after_second = commit_on(&db, second, plan(&[(103, 11, false), (104, 11, false)])).await;
    let new = Some(PACKAGE_25KG);
    assert_eq!(
        after_second,
        vec![(101, old), (102, old), (103, new), (104, new)]
    );
}

#[tokio::test]
async fn commit_stamps_only_new_lines_beside_kept_pin() {
    // Bar 105 is pinned to trade 12 and kept; only bars 101 and 103 are saved, each stamped.
    let snap = snapshot(
        &[trade(11, 501), trade(12, 503)],
        &[
            (103, 250_100, SILVER, PACKAGE_25KG),
            (101, 250_351, SILVER, PACKAGE_25KG),
        ],
        &[(105, 12, SILVER, PACKAGE_25KG)],
    );
    let db = FakeDb::new(&snap);
    let solved = plan(&[(105, 12, true), (103, 11, false), (101, 12, false)]);
    let rows = commit_on(&db, snap, solved).await;
    let stamp = Some(PACKAGE_25KG);
    assert_eq!(rows, vec![(101, stamp), (103, stamp)]);
}

#[tokio::test]
async fn commit_without_bar_meta_writes_nothing() {
    let mut snap = silver_snapshot();
    snap.bars.retain(|m| m.bar_id != BarId::new(102));
    let db = FakeDb::new(&snap);
    let before = db.committed();
    let conn = db.conn(snap);
    let e = conn
        .committer(Ok(silver_plan()))
        .commit(&ctx(), run(2))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(db.committed(), before, "committed state unchanged");
    assert_eq!(db.held(), 0, "no bar held");
}
