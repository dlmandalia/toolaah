//! CR-161 (FR-124): an exact-weight bar posts no excess entry, and a run whose party has only
//! sales due after the run date is refused before BEGIN.

use toolaah_alloc::commit::RunSnapshot;
use toolaah_ports::{ErrorCode, IstDate, Plan};
use toolaah_types::{BarId, TradeId};

use crate::support::{
    Calls, FakeDb, SILVER, SILVER_PACKAGE, ctx, first_field, plan, run, snapshot, trade,
};

const DUE_LATER: IstDate = IstDate {
    year: 2026,
    month: 12,
    day: 3,
};

#[tokio::test]
async fn commit_fr_124_exact_weight_posts_no_excess() {
    // A 30.0000 kg bar on a 30 kg package: the excess is 0.
    let snap = snapshot(
        &[trade(11, 501)],
        &[(101, 300_000, SILVER, SILVER_PACKAGE)],
        &[],
    );
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    let want = plan(&[(101, 11, false)]);

    let got = conn
        .committer(Ok(want.clone()))
        .commit(&ctx(), run(1))
        .await;

    assert_eq!(got, Ok(want));
    assert_eq!(conn.calls().post, 0);
    assert_eq!(conn.calls().commit, 1);
    let committed = db.committed();
    assert_eq!(committed.allocations.len(), 1);
    assert_eq!(committed.allocations[0].bar_id, BarId::new(101));
    assert!(committed.excess.is_empty());
    assert_eq!(committed.events.len(), 1);
}

#[tokio::test]
async fn commit_fr_124_exact_and_nonzero_posts_one_entry() {
    let snap = snapshot(
        &[trade(11, 501)],
        &[
            (101, 300_000, SILVER, SILVER_PACKAGE),
            (102, 300_422, SILVER, SILVER_PACKAGE),
        ],
        &[],
    );
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    let want = plan(&[(101, 11, false), (102, 11, false)]);

    let got = conn
        .committer(Ok(want.clone()))
        .commit(&ctx(), run(2))
        .await;

    assert_eq!(got, Ok(want));
    assert_eq!(conn.calls().post, 1);
    let committed = db.committed();
    assert_eq!(committed.allocations.len(), 2);
    let excess: Vec<i64> = committed.excess.iter().map(|e| e.qty_delta.e4()).collect();
    assert_eq!(excess, vec![422]);
    let bar_102 = committed
        .allocations
        .iter()
        .find(|a| a.bar_id == BarId::new(102))
        .map(|a| a.id);
    assert_eq!(committed.excess.first().map(|e| e.alloc_id), bar_102);
    assert_eq!(committed.events.len(), 1);
    // The event still lists both lines, the zero-excess one included.
    let after = committed.events[0].after.clone().unwrap_or_default();
    assert!(after.contains(r#""bar_id":101"#), "{after}");
    assert!(after.contains(r#""bar_id":102"#), "{after}");
}

#[tokio::test]
async fn commit_fr_124_future_only_is_refused_with_zero_writes() {
    let snap = RunSnapshot {
        not_due_until: Some(DUE_LATER),
        ..RunSnapshot::default()
    };
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);

    let e = conn
        .committer(Ok(Plan::default()))
        .commit(&ctx(), run(1))
        .await
        .unwrap_err();

    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, "sale is not due until 2026-12-03 (FR-124)");
    assert_eq!(e.fields.len(), 1);
    assert_eq!(first_field(&e), Some("date"));
    assert_eq!(e.fields.first().map(|f| f.rule.as_ref()), Some("not_due"));
    assert_eq!(
        conn.calls(),
        Calls {
            snapshot: 1,
            ..Calls::default()
        }
    );
    assert_eq!(db.committed(), Default::default());
}

#[tokio::test]
async fn commit_fr_124_mixed_party_allots_the_due_trade() {
    // Only the due trade 11 is a candidate; the store leaves `not_due_until` unset.
    let snap = snapshot(
        &[trade(11, 501)],
        &[(101, 300_351, SILVER, SILVER_PACKAGE)],
        &[],
    );
    assert_eq!(snap.not_due_until, None);
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    let want = plan(&[(101, 11, false)]);

    let got = conn
        .committer(Ok(want.clone()))
        .commit(&ctx(), run(1))
        .await;

    assert_eq!(got, Ok(want));
    let trades: Vec<TradeId> = db
        .committed()
        .allocations
        .iter()
        .map(|a| a.trade_id)
        .collect();
    assert_eq!(trades, vec![TradeId::new(11)]);
}

#[tokio::test]
async fn commit_fr_124_no_open_sale_is_an_empty_plan() {
    let snap = RunSnapshot::default();
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);

    let got = conn
        .committer(Ok(Plan::default()))
        .commit(&ctx(), run(1))
        .await;

    assert_eq!(got, Ok(Plan::default()));
    assert!(db.committed().allocations.is_empty());
}
