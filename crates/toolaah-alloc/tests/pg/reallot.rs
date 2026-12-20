//! `PgReallotStore`: `snapshot` (with the derived `reallot_state`) and the all-or-nothing `apply`.

use std::sync::Arc;

use toolaah_alloc::bar_cap::{CapHit, NARROW_BY_LOT};
use toolaah_alloc::pg::PgReallotStore;
use toolaah_alloc::reallot::{ApplyOutcome, ReadSet, Reallot, ReallotStore, RowRef};
use toolaah_ports::{
    Error, ErrorCode, IstDate, Plan, PlanLine, PriceState, ReallotState, Side, SolveBar, SolveTrade,
};
use toolaah_types::{AllocationId, BarId, LegalEntityId, TradeId, Version};

use crate::support::{
    Covering, FixedClock, NewTrade, RecordingCapLog, TODAY_TEXT, TestDb, World, clock, qty, sell,
    test_db,
};

fn store(db: &TestDb) -> PgReallotStore {
    PgReallotStore::new(db.pool.clone(), clock())
}

fn plan(lines: &[(i64, i64, bool)]) -> Plan {
    let mut p = Plan::default();
    p.lines = lines
        .iter()
        .map(|&(b, t, pinned)| PlanLine::new(BarId::new(b), TradeId::new(t), pinned))
        .collect();
    p
}

/// Trade `t1` (qty 900000) of Usha: `a1` on `b1` COMMITTED, `a2` on `b2` pinned, `a3` on `b3`
/// BILLED; `b4` free after a reversed allocation, `b5` free, `b6` held by Mohan's trade.
struct Fx {
    w: World,
    t1: i64,
    t2: i64,
    b: [i64; 6],
    a: [i64; 3],
}

async fn fx(db: &TestDb) -> Fx {
    let w = World::seed(db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 900_000)).await;
    let t2 = db.trade(sell(w.mohan, w.silver, 2, 300_000)).await;
    let mut b = [0; 6];
    for (i, slot) in b.iter_mut().enumerate() {
        let seq = i32::try_from(i).unwrap() + 1;
        *slot = db
            .bar(
                w.silver,
                w.silver_receipt,
                seq,
                &format!("S{seq}"),
                300_000 + i64::from(seq),
            )
            .await;
    }
    db.bar(w.gold, w.gold_receipt, 1, "G1", 1_000_000).await;
    let a = [
        db.allocation(b[0], t1, "COMMITTED", false).await,
        db.allocation(b[1], t1, "COMMITTED", true).await,
        db.allocation(b[2], t1, "BILLED", false).await,
    ];
    db.allocation(b[3], t1, "REVERSED", false).await;
    db.allocation(b[5], t2, "COMMITTED", false).await;
    Fx { w, t1, t2, b, a }
}

#[tokio::test]
async fn pg_reallot_snapshot_happy() {
    let Some(db) = test_db("ra_snap").await else {
        return;
    };
    let f = fx(&db).await;

    let snap = store(&db).snapshot(TradeId::new(f.t1)).await.unwrap();

    assert_eq!(
        snap.input.trades,
        vec![SolveTrade::new(
            TradeId::new(f.t1),
            Side::Sell,
            LegalEntityId::new(f.w.le),
            IstDate {
                year: 2026,
                month: 11,
                day: 30
            },
            1,
            qty(900_000),
            PriceState::OpenPriced,
        )]
    );
    assert_eq!(
        snap.input.pins,
        vec![
            PlanLine::new(BarId::new(f.b[1]), TradeId::new(f.t1), true),
            PlanLine::new(BarId::new(f.b[2]), TradeId::new(f.t1), false),
        ]
    );
    // Own non-pinned COMMITTED b1, free b4 and b5, and the pinned bars b2 and b3.
    let bars: Vec<SolveBar> = [0, 1, 2, 3, 4]
        .iter()
        .map(|&i| SolveBar::new(BarId::new(f.b[i]), qty(300_001 + i as i64)))
        .collect();
    assert_eq!(snap.input.bars, bars);
    assert_eq!(snap.version, Version::INITIAL);
    assert_eq!(snap.state, ReallotState::Done);
    let mut rows = vec![(RowRef::Trade(TradeId::new(f.t1)), Version::INITIAL)];
    rows.extend(
        [0, 1, 2, 3, 4]
            .iter()
            .map(|&i| (RowRef::Bar(BarId::new(f.b[i])), Version::INITIAL)),
    );
    rows.extend(
        f.a.iter()
            .map(|&a| (RowRef::Allocation(AllocationId::new(a)), Version::INITIAL)),
    );
    assert_eq!(snap.read_set, ReadSet { rows });
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_snapshot_not_found() {
    let Some(db) = test_db("ra_snap_nf").await else {
        return;
    };
    let got = store(&db).snapshot(TradeId::new(424_242)).await;

    assert_eq!(got.unwrap_err().code, ErrorCode::NotFound);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_snapshot_pending_vs_done() {
    let Some(db) = test_db("ra_state").await else {
        return;
    };
    let f = fx(&db).await;
    let s = store(&db);
    let state = || async { s.snapshot(TradeId::new(f.t1)).await.unwrap().state };

    assert_eq!(state().await, ReallotState::Done, "no outbox row");
    db.outbox_reallot(f.t1, 0, "NEW").await;
    assert_eq!(state().await, ReallotState::Done, "older version");
    db.outbox_reallot(f.t1, 1, "DONE").await;
    assert_eq!(state().await, ReallotState::Done, "row already done");
    db.outbox_reallot(f.t2, 1, "NEW").await;
    assert_eq!(state().await, ReallotState::Done, "another trade's row");
    db.outbox_reallot(f.t1, 1, "CLAIMED").await;
    assert_eq!(
        state().await,
        ReallotState::Pending,
        "claimed at this version"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_applied() {
    let Some(db) = test_db("ra_apply").await else {
        return;
    };
    let f = fx(&db).await;
    db.outbox_reallot(f.t1, 1, "NEW").await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    assert_eq!(snap.state, ReallotState::Pending);
    let before = db.allocation_rows().await;

    // Keep pins b2 (pinned) and b3 (billed), drop b1, add b4 and b5.
    let p = plan(&[
        (f.b[1], f.t1, true),
        (f.b[2], f.t1, true),
        (f.b[3], f.t1, false),
        (f.b[4], f.t1, false),
    ]);
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await
        .unwrap();

    assert_eq!(got, ApplyOutcome::Applied);
    let rows = db.allocation_rows().await;
    let by_id = |id: i64| rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(by_id(f.a[0]).state, "REVERSED");
    assert_eq!(by_id(f.a[0]).version, 2);
    for a in [f.a[1], f.a[2]] {
        let old = before.iter().find(|r| r.id == a).unwrap();
        assert_eq!(by_id(a), old, "pins untouched");
    }
    let new: Vec<_> = rows
        .iter()
        .filter(|r| r.id > before.last().unwrap().id)
        .collect();
    assert_eq!(new.len(), 2);
    for (r, bar) in new.iter().zip([f.b[3], f.b[4]]) {
        assert_eq!(r.bar_id, bar);
        assert_eq!(r.trade_id, f.t1);
        assert_eq!(r.state, "COMMITTED");
        assert!(!r.pinned);
        assert_eq!(r.delivery_date, TODAY_TEXT);
        assert_eq!(r.package_qty, Some(300_000));
    }
    assert_eq!(rows.len(), before.len() + 2, "nothing deleted");
    assert_eq!(db.trade_version(f.t1).await, 2);
    let after = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    assert_eq!(after.state, ReallotState::Done);
    assert_eq!(after.version, Version::new(2));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_stale_writes_nothing() {
    let Some(db) = test_db("ra_stale").await else {
        return;
    };
    let f = fx(&db).await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    let p = plan(&[
        (f.b[1], f.t1, true),
        (f.b[2], f.t1, true),
        (f.b[3], f.t1, false),
    ]);
    let before = db.allocation_rows().await;

    // A wrong trade version.
    let got = s
        .apply(TradeId::new(f.t1), Version::new(9), &snap.read_set, &p)
        .await;
    assert_eq!(got, Ok(ApplyOutcome::Stale));

    // A read-set bar changed after the snapshot.
    db.exec("UPDATE bar SET version = version + 1 WHERE id = $1", f.b[3])
        .await;
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;
    assert_eq!(got, Ok(ApplyOutcome::Stale));

    // A live allocation of the trade the snapshot did not see.
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    db.allocation(f.b[4], f.t1, "COMMITTED", false).await;
    let before_extra = db.allocation_rows().await;
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;
    assert_eq!(got, Ok(ApplyOutcome::Stale));

    assert_eq!(db.allocation_rows().await, before_extra);
    assert_eq!(&before_extra[..before.len()], &before[..]);
    assert_eq!(db.trade_version(f.t1).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_bar_allocated_writes_nothing() {
    let Some(db) = test_db("ra_bar").await else {
        return;
    };
    let f = fx(&db).await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    // Another trade takes free bar b5 after the snapshot (the bar row itself does not change).
    db.allocation(f.b[4], f.t2, "COMMITTED", false).await;
    let before = db.allocation_rows().await;
    let versions = db.trade_versions().await;

    let p = plan(&[
        (f.b[1], f.t1, true),
        (f.b[2], f.t1, true),
        (f.b[4], f.t1, false),
    ]);
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;

    assert_eq!(got.unwrap_err().code, ErrorCode::BarAllocated);
    assert_eq!(db.allocation_rows().await, before, "a1 is not reversed");
    assert_eq!(db.trade_versions().await, versions);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_foreign_plan_line_writes_nothing() {
    let Some(db) = test_db("ra_foreign").await else {
        return;
    };
    let f = fx(&db).await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    let before = db.allocation_rows().await;
    let versions = db.trade_versions().await;

    // A: free bar b5 named for Mohan's t2 while t1 is the trade being re-allotted.
    let p = plan(&[
        (f.b[1], f.t1, true),
        (f.b[2], f.t1, true),
        (f.b[4], f.t2, false),
    ]);
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;
    assert_eq!(got.unwrap_err().code, ErrorCode::Validation, "case A");
    assert_eq!(db.allocation_rows().await, before, "case A rows");
    assert_eq!(db.trade_versions().await, versions, "case A versions");

    // B: the only foreign line is for b1, a bar t1 already holds (never reaches the insert).
    let p = plan(&[
        (f.b[0], f.t2, false),
        (f.b[1], f.t1, true),
        (f.b[2], f.t1, true),
    ]);
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;
    assert_eq!(got.unwrap_err().code, ErrorCode::Validation, "case B");
    assert_eq!(db.allocation_rows().await, before, "case B rows");
    assert_eq!(db.trade_versions().await, versions, "case B versions");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_released_locked_writes_nothing() {
    let Some(db) = test_db("ra_locked").await else {
        return;
    };
    let f = fx(&db).await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(f.t1)).await.unwrap();
    let before = db.allocation_rows().await;

    // Billed b3 is left out of the plan.
    let p = plan(&[(f.b[1], f.t1, true), (f.b[3], f.t1, false)]);
    let got = s
        .apply(TradeId::new(f.t1), snap.version, &snap.read_set, &p)
        .await;

    assert_eq!(got.unwrap_err().code, ErrorCode::ReleasedLocked);
    assert_eq!(db.allocation_rows().await, before);
    assert_eq!(db.trade_version(f.t1).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_apply_empty_plan() {
    let Some(db) = test_db("ra_empty").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_200).await;
    let a1 = db.allocation(b1, t1, "COMMITTED", false).await;
    let a2 = db.allocation(b2, t1, "COMMITTED", true).await;
    let s = store(&db);
    let snap = s.snapshot(TradeId::new(t1)).await.unwrap();

    let got = s
        .apply(
            TradeId::new(t1),
            snap.version,
            &snap.read_set,
            &Plan::default(),
        )
        .await
        .unwrap();

    assert_eq!(got, ApplyOutcome::Applied);
    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 2, "no insert");
    let state = |id: i64| rows.iter().find(|r| r.id == id).unwrap().state.clone();
    assert_eq!(state(a1), "REVERSED");
    assert_eq!(state(a2), "COMMITTED", "pinned row stays");
    assert_eq!(db.trade_version(t1).await, 2);
    db.drop_schema().await;
}

/// The M11 bar limit (CR-044): `SolveInput::bars` never holds more.
const LIMIT: usize = 128;

/// Re-allot snapshot of a trade with `free` free silver bars seeded first (lower ids), then
/// `kept` live bars of the trade cycling COMMITTED, pinned COMMITTED and BILLED; asserts the bars
/// and the read set's bar rows are the kept bars plus the lowest-id free bars.
async fn reallot_cap_case(name: &str, free: i32, kept: i32, want_free: usize) {
    let Some(db) = test_db(name).await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let mut free_ids = Vec::new();
    for seq in 1..=free {
        free_ids.push(
            db.bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), 300_000)
                .await,
        );
    }
    let mut kept_ids = Vec::new();
    let mut pins = Vec::new();
    let mut allocs = Vec::new();
    for i in 0..kept {
        let seq = 10_000 + i;
        let b = db
            .bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), 300_000)
            .await;
        let (state, pinned) = [("COMMITTED", false), ("COMMITTED", true), ("BILLED", false)]
            [usize::try_from(i).unwrap() % 3];
        allocs.push(db.allocation(b, t1, state, pinned).await);
        if pinned || state == "BILLED" {
            pins.push(PlanLine::new(BarId::new(b), TradeId::new(t1), pinned));
        }
        kept_ids.push(b);
    }

    let snap = store(&db).snapshot(TradeId::new(t1)).await.unwrap();

    let mut want: Vec<i64> = free_ids.iter().copied().take(want_free).collect();
    want.extend(&kept_ids);
    want.sort_unstable();
    let got: Vec<i64> = snap.input.bars.iter().map(|b| b.id.get()).collect();
    assert_eq!(got, want);
    let read_bars: Vec<i64> = snap
        .read_set
        .rows
        .iter()
        .filter_map(|(r, _)| match r {
            RowRef::Bar(b) => Some(b.get()),
            _ => None,
        })
        .collect();
    assert_eq!(read_bars, want, "the read set holds the same capped bars");
    let read_allocs: Vec<i64> = snap
        .read_set
        .rows
        .iter()
        .filter_map(|(r, _)| match r {
            RowRef::Allocation(a) => Some(a.get()),
            _ => None,
        })
        .collect();
    assert_eq!(
        read_allocs, allocs,
        "every live allocation stays in the read set"
    );
    assert_eq!(snap.input.pins, pins);
    let free = usize::try_from(free).unwrap();
    let want_hit = (free > want_free).then_some(CapHit { free_bars: free });
    assert_eq!(
        snap.bar_cap, want_hit,
        "bar_cap reports the dropped free bars"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_reallot_cap_128_free_no_kept() {
    reallot_cap_case("ra_cap_128", 128, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_reallot_cap_129_free_no_kept() {
    reallot_cap_case("ra_cap_129", 129, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_reallot_cap_300_free_no_kept() {
    reallot_cap_case("ra_cap_300", 300, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_reallot_cap_128_free_with_kept() {
    reallot_cap_case("ra_cap_128k", 128, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_reallot_cap_129_free_with_kept() {
    reallot_cap_case("ra_cap_129k", 129, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_reallot_cap_300_free_with_kept() {
    reallot_cap_case("ra_cap_300k", 300, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_reallot_cap_kept_over_limit_offers_no_free() {
    reallot_cap_case("ra_cap_kept", 5, 129, 0).await;
}

/// CR-106: re-allot of a pending trade (qty 60 kg) over `light` free bars of 0.1 kg then `heavy`
/// of 30 kg, solved by `Covering` with a recording `CapLog`; returns the result, the hits and the
/// trade's live allocation count.
async fn reallot_cap_hit_case(
    name: &str,
    light: i32,
    heavy: i32,
) -> Option<(Result<(), Error>, Vec<CapHit>, usize)> {
    let db = test_db(name).await?;
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    for seq in 1..=light + heavy {
        let weight = if seq <= light { 1_000 } else { 300_000 };
        db.bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), weight)
            .await;
    }
    db.outbox_reallot(t1, 1, "NEW").await;
    let log = RecordingCapLog::default();
    let got = Reallot::new(store(&db), Covering, FixedClock)
        .with_cap_log(Arc::new(log.clone()))
        .reallot(TradeId::new(t1), Version::INITIAL)
        .await;
    let live = db
        .allocation_rows()
        .await
        .iter()
        .filter(|r| r.trade_id == t1 && r.state != "REVERSED")
        .count();
    db.drop_schema().await;
    Some((got, log.hits(), live))
}

#[tokio::test]
async fn pg_reallot_cap_hit_128_free_coverable_is_a_plan_and_no_log() {
    let Some((got, hits, live)) = reallot_cap_hit_case("ra_hit_128", 0, 128).await else {
        return;
    };
    assert_eq!(got, Ok(()));
    assert_eq!(live, 2);
    assert_eq!(hits, Vec::new());
}

#[tokio::test]
async fn pg_reallot_cap_hit_129_free_beyond_window_is_narrow_by_lot() {
    // The lowest 128 bars are light; only bar 129 could cover the trade.
    let Some((got, hits, live)) = reallot_cap_hit_case("ra_hit_129x", 128, 1).await else {
        return;
    };
    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, NARROW_BY_LOT);
    assert_eq!(live, 0);
    assert_eq!(hits, vec![CapHit { free_bars: 129 }]);
}

#[tokio::test]
async fn pg_reallot_cap_hit_129_free_coverable_is_a_plan_and_logs() {
    let Some((got, hits, live)) = reallot_cap_hit_case("ra_hit_129", 0, 129).await else {
        return;
    };
    assert_eq!(got, Ok(()));
    assert_eq!(live, 2);
    assert_eq!(hits, vec![CapHit { free_bars: 129 }]);
}

/// CR-189 (FR-124): the snapshot carries a sale's `promised_date` (HOLD is `Some(None)`) and
/// `None` for a buy; re-allot of a sale promised after today, with one free bar that fits it,
/// writes no allocation and leaves the bar free.
#[tokio::test]
async fn pg_reallot_future_sale_gets_no_bar() {
    let Some(db) = test_db("ra_future").await else {
        return;
    };
    let w = World::seed(&db).await;
    let future = NewTrade {
        promised: Some("2026-12-10"),
        ..sell(w.usha, w.silver, 1, 300_000)
    };
    let t1 = db.trade(future).await;
    let hold = db
        .trade(NewTrade {
            promised: None,
            ..sell(w.usha, w.silver, 2, 300_000)
        })
        .await;
    let buy = db
        .trade(NewTrade {
            side: "buy",
            ..sell(w.mohan, w.silver, 3, 300_000)
        })
        .await;
    let bar = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_000).await;
    db.outbox_reallot(t1, 1, "NEW").await;
    let s = store(&db);
    let promised = |t: i64| {
        let s = s.clone();
        async move {
            s.snapshot(TradeId::new(t))
                .await
                .unwrap()
                .sale_promised_date
        }
    };
    let dec_10 = IstDate {
        year: 2026,
        month: 12,
        day: 10,
    };
    assert_eq!(promised(t1).await, Some(Some(dec_10)));
    assert_eq!(promised(hold).await, Some(None), "HOLD");
    assert_eq!(promised(buy).await, None, "a buy");

    let got = Reallot::new(s.clone(), Covering, FixedClock)
        .reallot(TradeId::new(t1), Version::INITIAL)
        .await;

    assert_eq!(got, Ok(()));
    let rows = db.allocation_rows().await;
    assert!(
        !rows.iter().any(|r| r.trade_id == t1 || r.bar_id == bar),
        "no allocation for the sale or on the bar: {rows:?}"
    );
    let snap = s.snapshot(TradeId::new(t1)).await.unwrap();
    assert_eq!(snap.version, Version::INITIAL, "no version bump");
    assert!(
        snap.input.bars.iter().any(|b| b.id == BarId::new(bar)),
        "bar {bar} stays free"
    );
    db.drop_schema().await;
}
