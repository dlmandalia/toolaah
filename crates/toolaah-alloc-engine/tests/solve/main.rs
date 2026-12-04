//! CR-041 tests for the public M11 `solve` and the `Solver` engine (FR-18, FR-82..84;
//! 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).
//! Every test name starts with `solve_`, so `-E 'test(/^solve_/)'` selects them all.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use bumpalo::Bump;
use toolaah_alloc_engine::fifo::fifo_order;
use toolaah_alloc_engine::least_excess::least_excess;
use toolaah_alloc_engine::pins::split_pins;
use toolaah_alloc_engine::solve::{Solver, solve};
use toolaah_ports::{
    AllocEngine, IstDate, Plan, PlanLine, PriceState, Side, SolveBar, SolveErr, SolveInput,
    SolveTrade,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

// Requirement 8(e): the engine can sit behind `Arc<dyn AllocEngine>`.
const _: fn() = || {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Solver>();
};

fn day(d: u8) -> IstDate {
    IstDate {
        year: 2026,
        month: 11,
        day: d,
    }
}

fn trade(id: i64, d: u8, serial: i32, qty: i64, priced: bool) -> SolveTrade {
    let state = if priced {
        PriceState::OpenPriced
    } else {
        PriceState::OpenUnpriced
    };
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(7),
        day(d),
        serial,
        Qty::from_e4(qty),
        state,
    )
}

fn bar(id: i64, weight: i64) -> SolveBar {
    SolveBar::new(BarId::new(id), Qty::from_e4(weight))
}

/// Builds bars with ids 1.. in input order from e4 weights.
fn bars_of(weights: &[i64]) -> Vec<SolveBar> {
    weights.iter().zip(1..).map(|(&w, id)| bar(id, w)).collect()
}

fn pin(bar_id: i64, trade_id: i64) -> PlanLine {
    PlanLine::new(BarId::new(bar_id), TradeId::new(trade_id), true)
}

fn line(bar_id: i64, trade_id: i64) -> PlanLine {
    PlanLine::new(BarId::new(bar_id), TradeId::new(trade_id), false)
}

fn input(trades: Vec<SolveTrade>, bars: Vec<SolveBar>, pins: Vec<PlanLine>) -> SolveInput {
    let mut i = SolveInput::default();
    i.trades = trades;
    i.bars = bars;
    i.pins = pins;
    i
}

/// Runs the free `solve` with a clear flag and a fresh arena.
fn run(i: &SolveInput) -> Result<Plan, SolveErr> {
    let cancel = AtomicBool::new(false);
    let bump = Bump::new();
    solve(i, &cancel, &bump)
}

/// Reference: chains `split_pins` -> `fifo_order` -> `least_excess` by hand (requirement 8a).
fn chained(i: &SolveInput) -> Result<Plan, SolveErr> {
    let cancel = AtomicBool::new(false);
    let bump = Bump::new();
    let split = split_pins(i, &bump)?;
    let mut lines = split.kept.to_vec();
    let mut free = split.free_bars.to_vec();
    for t in fifo_order(split.open_trades, &bump) {
        let chosen = least_excess(t.qty, &free, &cancel, &bump)?;
        lines.extend(chosen.bars.iter().map(|&id| PlanLine::new(id, t.id, false)));
        free.retain(|b| !chosen.bars.contains(&b.id));
    }
    let mut plan = Plan::default();
    plan.lines = lines;
    Ok(plan)
}

/// GC-04a: 004645 = 30.0422, 004647 = 30.0351; two trades of 30.0000.
fn gc04a() -> SolveInput {
    input(
        vec![
            trade(2, 28, 2, 300_000, true),
            trade(1, 28, 1, 300_000, true),
        ],
        vec![bar(4645, 300_422), bar(4647, 300_351)],
        vec![],
    )
}

/// The long-search input of `tests/least_excess`: 100 distinct even weights, an odd qty near
/// half the total, so no subset has zero excess and the search runs long.
fn long_search() -> SolveInput {
    let weights: Vec<i64> = (0..100).map(|i| 300_000 + 2 * i).collect();
    let total: i64 = weights.iter().sum();
    input(
        vec![trade(1, 28, 1, (total / 2) | 1, true)],
        bars_of(&weights),
        vec![],
    )
}

#[test]
fn solve_matches_chained_on_fixtures() {
    // GC-04a: 4647 goes to the older trade (1), 4645 to the newer one (2).
    let gc = gc04a();
    let plan = run(&gc).expect("gc04a");
    assert_eq!(plan.lines, vec![line(4647, 1), line(4645, 2)]);
    assert_eq!(Ok(plan), chained(&gc));

    let mut fixtures = Vec::new();

    // pins_at_fr_84_a: pins 11 -> 1 and 13 -> 2, the rest too light, then with enough bars.
    let pin_trades = vec![
        trade(1, 28, 1, 100_000, true),
        trade(2, 28, 2, 50_000, true),
        trade(3, 28, 3, 80_000, true),
    ];
    let pin_bars = vec![
        bar(10, 30_000),
        bar(11, 60_000),
        bar(12, 20_000),
        bar(13, 40_000),
        bar(14, 10_000),
        bar(15, 25_000),
    ];
    fixtures.push(input(
        pin_trades.clone(),
        pin_bars.clone(),
        vec![pin(11, 1), pin(13, 2)],
    ));
    let mut more_bars = pin_bars.clone();
    more_bars.extend([bar(16, 50_000), bar(17, 45_000), bar(18, 35_000)]);
    fixtures.push(input(
        pin_trades.clone(),
        more_bars.clone(),
        vec![pin(11, 1), pin(13, 2)],
    ));
    // Fully covered trade, and pins_invalid_dropped style pins that are all dropped.
    fixtures.push(input(
        pin_trades.clone(),
        more_bars.clone(),
        vec![pin(11, 2)],
    ));
    fixtures.push(input(
        pin_trades.clone(),
        more_bars.clone(),
        vec![pin(10, 99), pin(99, 1), pin(14, 1), pin(14, 3)],
    ));

    // fifo_at_fr_18_a / fifo_at_fr_82_a: shuffled days and serials, with unpriced trades.
    let mut fifo_trades = vec![
        trade(1, 30, 1, 100_000, true),
        trade(2, 29, 9, 100_000, true),
        trade(3, 27, 7, 100_000, true),
        trade(4, 29, 4, 100_000, true),
        trade(5, 28, 2, 100_000, true),
        trade(6, 30, 0, 100_000, true),
        trade(7, 27, 8, 100_000, true),
    ];
    fifo_trades.insert(0, trade(100, 1, i32::MIN, 100_000, false));
    fifo_trades.insert(3, trade(101, 29, 4, 100_000, false));
    let fifo_bars = bars_of(&[
        100_500, 99_000, 101_000, 50_000, 50_000, 100_100, 120_000, 100_000, 30_000, 70_100,
        200_000,
    ]);
    fixtures.push(input(fifo_trades, fifo_bars, vec![]));
    // Same day and serial keep input order.
    fixtures.push(input(
        vec![
            trade(30, 3, 5, 60_000, true),
            trade(10, 3, 5, 60_000, true),
            trade(20, 3, 5, 60_000, true),
            trade(5, 2, 5, 60_000, true),
        ],
        bars_of(&[60_100, 60_050, 30_000, 30_000, 60_000, 61_000]),
        vec![],
    ));

    // least_excess_at_fr_83_a decoys and ties, one trade each.
    for (weights, qty) in [
        (vec![60, 50, 50], 100),
        (vec![65, 40, 35, 30], 70),
        (
            vec![300_900, 150_200, 150_150, 149_990, 99_000, 51_100],
            300_000,
        ),
        (vec![50, 100, 50, 100], 100),
        (vec![0, -10, 40, 0, -1, 60], 100),
    ] {
        fixtures.push(input(
            vec![trade(1, 28, 1, qty, true)],
            bars_of(&weights),
            vec![],
        ));
    }
    // 100 equal bars and exact multiples.
    fixtures.push(input(
        vec![
            trade(1, 28, 1, 300_000 * 37, true),
            trade(2, 28, 2, 300_000 * 20, true),
        ],
        bars_of(&[300_000; 100]),
        vec![],
    ));
    // Empty input, and qty <= 0.
    fixtures.push(SolveInput::default());
    fixtures.push(input(
        vec![trade(1, 28, 1, 0, true), trade(2, 28, 2, -5, true)],
        bars_of(&[10, 20]),
        vec![],
    ));

    for (n, f) in fixtures.iter().enumerate() {
        assert_eq!(run(f), chained(f), "fixture {n}");
    }
}

#[test]
fn solve_plan_order_pins_then_fifo() {
    // Trade 1 is newer (day 29) and pinned to bar 11; trade 2 is older (day 28); trade 3 is
    // unpriced. The pin on 14 names the unpriced trade, so it is dropped.
    let i = input(
        vec![
            trade(1, 29, 1, 70_000, true),
            trade(2, 28, 5, 30_000, true),
            trade(3, 27, 1, 10_000, false),
        ],
        vec![
            bar(10, 30_000),
            bar(11, 25_000),
            bar(12, 35_000),
            bar(13, 20_000),
            bar(14, 10_000),
        ],
        vec![pin(11, 1), pin(14, 3)],
    );
    let plan = run(&i).expect("solves");
    // Kept pin first; then trade 2 (older) takes 10 exactly; then trade 1's remaining 45,000
    // takes 12 + 14 in input order. Trade 3 gets nothing.
    assert_eq!(
        plan.lines,
        vec![pin(11, 1), line(10, 2), line(12, 1), line(14, 1)]
    );
    assert_eq!(Ok(plan), chained(&i));
}

#[test]
fn solve_errors_typed() {
    let many_bars = input(
        vec![trade(1, 28, 1, 100_000, true)],
        (0..101).map(|n| bar(n, 10_000)).collect(),
        vec![],
    );
    let before = many_bars.clone();
    assert_eq!(run(&many_bars), Err(SolveErr::TooMany(101)));
    assert_eq!(many_bars, before);

    let many_pins = input(
        vec![trade(1, 28, 1, 100_000, true)],
        (0..100).map(|n| bar(n, 10_000)).collect(),
        (0..101).map(|n| pin(n % 100, 1)).collect(),
    );
    assert_eq!(run(&many_pins), Err(SolveErr::TooMany(101)));

    // The second trade cannot be covered: the whole solve fails, no partial plan.
    let uncoverable = input(
        vec![trade(1, 28, 1, 30_000, true), trade(2, 28, 2, 50_000, true)],
        vec![bar(10, 30_000), bar(11, 20_000)],
        vec![],
    );
    assert_eq!(run(&uncoverable), Err(SolveErr::Infeasible));

    // A flag set before the call gives Deadline even for an input that solves.
    let gc = gc04a();
    assert!(run(&gc).is_ok());
    let bump = Bump::new();
    assert_eq!(
        solve(&gc, &AtomicBool::new(true), &bump),
        Err(SolveErr::Deadline)
    );
    // TooMany is checked before the flag, as in least_excess.
    assert_eq!(
        solve(&many_bars, &AtomicBool::new(true), &bump),
        Err(SolveErr::TooMany(101))
    );
}

#[test]
fn solve_deadline_mid_search() {
    let long = long_search();
    let cancel = AtomicBool::new(false);
    let (done_tx, done_rx) = mpsc::channel();
    let (result, in_time) = thread::scope(|s| {
        let flag = &cancel;
        let setter = s.spawn(move || {
            thread::sleep(Duration::from_millis(50));
            flag.store(true, Ordering::Release);
            done_rx.recv_timeout(Duration::from_secs(5)).is_ok()
        });
        let bump = Bump::new();
        let result = solve(&long, &cancel, &bump);
        done_tx.send(()).expect("setter waits");
        (result, setter.join().expect("setter joins"))
    });
    assert_eq!(result, Err(SolveErr::Deadline));
    assert!(in_time, "returned within 5 s of the flag being set");
}

#[test]
fn solve_solver_via_dyn_alloc_engine() {
    let engine = Solver::new();
    let e: &dyn AllocEngine = &engine;
    let gc = gc04a();
    let first = e.solve(&gc).expect("first");
    assert_eq!(Ok(first.clone()), run(&gc));
    let second = e.solve(&gc).expect("second");
    assert_eq!(first, second);

    // Errors pass through unchanged, and the engine still works after one.
    let many_bars = input(vec![], (0..101).map(|n| bar(n, 1)).collect(), vec![]);
    assert_eq!(e.solve(&many_bars), Err(SolveErr::TooMany(101)));
    assert_eq!(e.solve(&gc), Ok(first));

    let d: &dyn AllocEngine = &Solver::default();
    assert_eq!(d.solve(&gc), run(&gc));
}

#[test]
fn solve_solver_arc_two_threads() {
    let engine = Arc::new(Solver::new());
    let gc = gc04a();
    let want = run(&gc).expect("reference");
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let engine = Arc::clone(&engine);
            let gc = gc.clone();
            thread::spawn(move || {
                let e: &dyn AllocEngine = engine.as_ref();
                (0..20).map(|_| e.solve(&gc)).collect::<Vec<_>>()
            })
        })
        .collect();
    for h in handles {
        for got in h.join().expect("thread joins") {
            assert_eq!(got.as_ref(), Ok(&want));
        }
    }
}
