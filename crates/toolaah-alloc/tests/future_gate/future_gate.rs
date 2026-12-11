//! FR-124 FUTURE gate: AT-FR-124-a/b/c (07a-test-plan-annex) and the G13 edge cases.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use toolaah_alloc::future_gate::{
    DeliveryStatus, FutureGate, GateOutcome, GateTrade, SkipReason, is_allottable, is_due,
};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Ledger, MockDb, MockLedger, NewEvent, Source, UtcTime,
};
use toolaah_types::{BarId, TradeId, Version};

use crate::fakes::{CountingClock, FakeStore, lock};

/// 2026-11-27T06:30:00Z = 12:00 IST on 27-11-2026.
const NOV_27: UtcTime = UtcTime::from_unix_micros(1_795_761_000_000_000);
/// 2026-11-30T06:30:00Z = 12:00 IST on 30-11-2026.
const NOV_30: UtcTime = UtcTime::from_unix_micros(1_796_020_200_000_000);
/// 2026-11-29T18:30:00Z = 00:00 IST on 30-11-2026.
const NOV_30_MIDNIGHT_IST: UtcTime = UtcTime::from_unix_micros(1_795_977_000_000_000);

fn day(d: u8) -> IstDate {
    IstDate {
        year: 2026,
        month: 11,
        day: d,
    }
}

fn sale(id: i64, promised: Option<IstDate>) -> GateTrade {
    GateTrade {
        id: TradeId::new(id),
        promised_date: promised,
        pending: 2,
        status: DeliveryStatus::Open,
        void: false,
    }
}

fn gate(now: UtcTime, store: FakeStore) -> (FutureGate<FakeStore>, Arc<CountingClock>) {
    let clock = CountingClock::at(now);
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    (FutureGate::new(dyn_clock, store), clock)
}

/// Runs `guard_one` with a closure that counts its calls and returns one bar.
async fn guard(
    g: &FutureGate<FakeStore>,
    id: i64,
) -> (
    Result<GateOutcome<Vec<BarId>>, Error>,
    u32,
    Vec<(GateTrade, IstDate)>,
) {
    let calls = Arc::new(AtomicU32::new(0));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (c, s) = (calls.clone(), seen.clone());
    let out = g
        .guard_one(TradeId::new(id), move |t, today| async move {
            c.fetch_add(1, Ordering::SeqCst);
            s.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((t, today));
            Ok(vec![BarId::new(901)])
        })
        .await;
    let seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    (out, calls.load(Ordering::SeqCst), seen)
}

fn skipped(out: &Result<GateOutcome<Vec<BarId>>, Error>, reason: SkipReason) -> bool {
    matches!(out, Ok(GateOutcome::Skipped(r)) if *r == reason)
}

#[tokio::test]
async fn at_fr_124_a() {
    // Sale due 30-11, today 27-11: 0 bars.
    let (g, _) = gate(NOV_27, FakeStore::with(vec![sale(1, Some(day(30)))]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades.is_empty() && el.today == day(27)));
    let (out, calls, _) = guard(&g, 1).await;
    assert!(skipped(&out, SkipReason::Future));
    assert_eq!(calls, 0);
}

#[tokio::test]
async fn at_fr_124_b() {
    // Same sale on 30-11: allot.
    let t = sale(1, Some(day(30)));
    let (g, _) = gate(NOV_30, FakeStore::with(vec![t.clone()]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades == vec![t.clone()] && el.today == day(30)));
    let (out, calls, seen) = guard(&g, 1).await;
    assert!(matches!(&out, Ok(GateOutcome::Allotted(b)) if *b == vec![BarId::new(901)]));
    assert_eq!(calls, 1);
    assert_eq!(seen, vec![(t, day(30))]);
}

#[tokio::test]
async fn at_fr_124_c() {
    // An allot attempt before the due day writes nothing: no txn, no ledger append, 0 bars.
    let (g, _) = gate(NOV_27, FakeStore::with(vec![sale(1, Some(day(30)))]));
    let mut db = MockDb::new();
    db.expect_tx().times(0);
    let mut ledger = MockLedger::new();
    ledger.expect_append().times(0);
    let db: Arc<dyn Db> = Arc::new(db);
    let ledger: Arc<dyn Ledger> = Arc::new(ledger);
    let calls = Arc::new(AtomicU32::new(0));
    let c = calls.clone();
    let out = g
        .guard_one(TradeId::new(1), move |t, _today| async move {
            c.fetch_add(1, Ordering::SeqCst);
            let mut tx = db.tx().await?;
            let ev = NewEvent::new(
                NOV_27,
                "919800000001",
                Source::Wa,
                "allocation.commit",
                "trade",
                format!("{:?}", t.id),
                Version::INITIAL,
            );
            ledger.append(&mut tx, ev).await?;
            tx.commit().await?;
            Ok(vec![BarId::new(901)])
        })
        .await;
    assert!(matches!(out, Ok(GateOutcome::Skipped(SkipReason::Future))));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn past_due_still_allottable() {
    let t = sale(1, Some(day(29)));
    let (g, _) = gate(NOV_30, FakeStore::with(vec![t.clone()]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades == vec![t.clone()]));
    let (out, calls, _) = guard(&g, 1).await;
    assert!(matches!(out, Ok(GateOutcome::Allotted(_))));
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn hold_never_eligible() {
    let (g, _) = gate(NOV_30, FakeStore::with(vec![sale(1, None)]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades.is_empty()));
    let (out, calls, _) = guard(&g, 1).await;
    assert!(skipped(&out, SkipReason::Hold));
    assert_eq!(calls, 0);
}

#[tokio::test]
async fn g13_status_filter_enforced_by_gate() {
    let void = GateTrade {
        void: true,
        ..sale(1, Some(day(30)))
    };
    let no_pending = GateTrade {
        pending: 0,
        ..sale(2, Some(day(30)))
    };
    let delivered = GateTrade {
        status: DeliveryStatus::Delivered,
        ..sale(3, Some(day(30)))
    };
    let part = GateTrade {
        status: DeliveryStatus::PartDelivered,
        ..sale(4, Some(day(30)))
    };
    let (g, _) = gate(
        NOV_30,
        FakeStore::with(vec![void, no_pending, delivered, part.clone()]),
    );
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades == vec![part.clone()]));
    for id in 1..=3 {
        let (out, calls, _) = guard(&g, id).await;
        assert!(skipped(&out, SkipReason::NotOpen), "trade {id}");
        assert_eq!(calls, 0, "trade {id}");
    }
    let (out, calls, _) = guard(&g, 4).await;
    assert!(matches!(out, Ok(GateOutcome::Allotted(_))));
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn not_open_wins_over_hold_and_future() {
    let void_hold = GateTrade {
        void: true,
        ..sale(1, None)
    };
    let delivered_future = GateTrade {
        status: DeliveryStatus::Delivered,
        ..sale(2, Some(day(30)))
    };
    let (g, _) = gate(NOV_27, FakeStore::with(vec![void_hold, delivered_future]));
    for id in 1..=2 {
        let (out, calls, _) = guard(&g, id).await;
        assert!(skipped(&out, SkipReason::NotOpen), "trade {id}");
        assert_eq!(calls, 0);
    }
}

#[tokio::test]
async fn not_found_skips() {
    let (g, _) = gate(NOV_30, FakeStore::default());
    let (out, calls, _) = guard(&g, 99).await;
    assert!(skipped(&out, SkipReason::NotFound));
    assert_eq!(calls, 0);
}

#[tokio::test]
async fn ist_boundary() {
    let t = sale(1, Some(day(30)));
    let (g, _) = gate(NOV_30_MIDNIGHT_IST, FakeStore::with(vec![t.clone()]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades == vec![t.clone()] && el.today == day(30)));

    let before = UtcTime::from_unix_micros(NOV_30_MIDNIGHT_IST.unix_micros() - 1_000_000);
    let (g, _) = gate(before, FakeStore::with(vec![t]));
    let e = g.eligible().await;
    assert!(matches!(&e, Ok(el) if el.trades.is_empty() && el.today == day(29)));
    let (out, _, _) = guard(&g, 1).await;
    assert!(skipped(&out, SkipReason::Future));
}

#[tokio::test]
async fn today_read_once_per_run() {
    let store = FakeStore::with(vec![sale(1, Some(day(30)))]);
    let (g, clock) = gate(NOV_30, store.clone());
    assert!(g.eligible().await.is_ok());
    assert_eq!(clock.today_calls(), 1);
    assert_eq!(store.due_calls(), vec![day(30)]);

    let (out, _, _) = guard(&g, 1).await;
    assert!(matches!(out, Ok(GateOutcome::Allotted(_))));
    assert_eq!(clock.today_calls(), 2);
    assert_eq!(store.one_calls(), 1);
}

#[tokio::test]
async fn errors_pass_through() {
    let store = FakeStore::with(vec![sale(1, Some(day(30)))]);
    lock(&store.state).err = Some(Error::new(ErrorCode::Internal, "store down"));
    let (g, _) = gate(NOV_30, store);
    assert!(matches!(g.eligible().await, Err(e) if e.code == ErrorCode::Internal));
    let (out, calls, _) = guard(&g, 1).await;
    assert!(matches!(out, Err(e) if e.code == ErrorCode::Internal));
    assert_eq!(calls, 0);

    let (g, _) = gate(NOV_30, FakeStore::with(vec![sale(1, Some(day(30)))]));
    let out: Result<GateOutcome<()>, Error> = g
        .guard_one(TradeId::new(1), |_, _| async {
            Err(Error::new(ErrorCode::BarAllocated, "taken"))
        })
        .await;
    assert!(matches!(out, Err(e) if e.code == ErrorCode::BarAllocated));
}

#[test]
fn is_due_cases() {
    let today = day(30);
    assert!(!is_due(None, today));
    assert!(is_due(Some(day(29)), today));
    assert!(is_due(Some(day(30)), today));
    assert!(!is_due(
        Some(IstDate {
            year: 2026,
            month: 12,
            day: 1,
        }),
        today
    ));
}

#[test]
fn is_allottable_cases() {
    let today = day(30);
    assert!(is_allottable(&sale(1, Some(day(30))), today));
    assert!(!is_allottable(&sale(1, Some(day(30))), day(27)));
    assert!(!is_allottable(&sale(1, None), today));
    let part = GateTrade {
        status: DeliveryStatus::PartDelivered,
        ..sale(1, Some(day(30)))
    };
    assert!(is_allottable(&part, today));
    let neg = GateTrade {
        pending: -1,
        ..sale(1, Some(day(30)))
    };
    assert!(!is_allottable(&neg, today));
}
