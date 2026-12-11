//! CR-041 tests for the public M11 `solve` and the `Solver` engine (FR-18, FR-82..84;
//! 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).
//! Every test name starts with `solve_`, so `-E 'test(/^solve_/)'` selects them all.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use bumpalo::Bump;
use toolaah_alloc_engine::fifo::fifo_order;
use toolaah_alloc_engine::least_excess::least_excess;
use toolaah_alloc_engine::pins::split_pins;
use toolaah_alloc_engine::solve::{Solver, solve, solve_with};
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
    let mut needs_review = false;
    for t in fifo_order(split.open_trades, &bump) {
        let chosen = least_excess(t.qty, &free, &cancel, &bump)?;
        lines.extend(chosen.bars.iter().map(|&id| PlanLine::new(id, t.id, false)));
        free.retain(|b| !chosen.bars.contains(&b.id));
        needs_review |= chosen.needs_review;
    }
    let mut plan = Plan::default();
    plan.lines = lines;
    plan.needs_review = needs_review;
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

/// Fixed seed for the CR-044 120x24 reference input.
const SEED: u64 = 0x0C0F_FEE0_0044;

/// splitmix64, copied from `tests/solve_alloc` (test binaries cannot share code).
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// CR-044 reference (U2.17 bench shape): 120 bars of 31 kg +- 0.5 kg with distinct ids, and
/// 24 priced trades with distinct serials, each asking for 1 to 5 bars' worth.
fn ref_120x24() -> SolveInput {
    let mut rng = SplitMix(SEED);
    let bars: Vec<SolveBar> = (1..=120)
        .map(|id| {
            bar(
                id,
                305_000 + i64::try_from(rng.below(10_001)).expect("small"),
            )
        })
        .collect();
    let trades: Vec<SolveTrade> = (1..=24)
        .map(|n| {
            let count = 1 + i64::try_from(rng.below(5)).expect("small");
            let d = 1 + u8::try_from(rng.below(28)).expect("small");
            trade(
                n,
                d,
                i32::try_from(n).expect("small"),
                count * 310_000,
                true,
            )
        })
        .collect();
    input(trades, bars, vec![])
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
        (0..129).map(|n| bar(n, 10_000)).collect(),
        vec![],
    );
    let before = many_bars.clone();
    assert_eq!(run(&many_bars), Err(SolveErr::TooMany(129)));
    assert_eq!(many_bars, before);

    let many_pins = input(
        vec![trade(1, 28, 1, 100_000, true)],
        (0..128).map(|n| bar(n, 10_000)).collect(),
        (0..129).map(|n| pin(n % 128, 1)).collect(),
    );
    assert_eq!(run(&many_pins), Err(SolveErr::TooMany(129)));

    // The second trade cannot be covered: the whole solve fails, no partial plan.
    let uncoverable = input(
        vec![trade(1, 28, 1, 30_000, true), trade(2, 28, 2, 50_000, true)],
        vec![bar(10, 30_000), bar(11, 20_000)],
        vec![],
    );
    assert_eq!(run(&uncoverable), Err(SolveErr::Infeasible));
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
    let many_bars = input(vec![], (0..129).map(|n| bar(n, 1)).collect(), vec![]);
    assert_eq!(e.solve(&many_bars), Err(SolveErr::TooMany(129)));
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

#[test]
fn solve_full_128_bars() {
    let i = input(
        vec![
            trade(1, 28, 1, 300_000 * 50, true),
            trade(2, 28, 2, 300_000 * 40, true),
            trade(3, 28, 3, 300_000 * 38, true),
        ],
        bars_of(&[300_000; 128]),
        vec![],
    );
    let plan = run(&i).expect("128 bars solve");
    assert_eq!(plan.lines.len(), 128);
    assert_eq!(Ok(plan), chained(&i));
}

#[test]
fn solve_nfr_timed_120x24_within_cap() {
    let i = ref_120x24();
    assert_eq!(i.bars.len(), 120);
    assert_eq!(i.trades.len(), 24);
    let demand: i64 = i.trades.iter().map(|t| t.qty.e4()).sum();
    let supply: i64 = i.bars.iter().map(|b| b.weight.e4()).sum();
    assert!(demand <= supply, "demand {demand} within supply {supply}");

    // CR-048: no wall-clock cap; the plan is exact and unflagged (ADR-012-m11).
    let plan = run(&i).expect("120x24 solves");
    assert!(!plan.needs_review);
    assert_eq!(Ok(plan.clone()), chained(&i));

    let mut used: Vec<BarId> = plan.lines.iter().map(|l| l.bar_id).collect();
    used.sort_by_key(|b| b.get());
    let n = used.len();
    used.dedup();
    assert_eq!(used.len(), n, "no bar twice");
    for t in &i.trades {
        let chosen: i64 = plan
            .lines
            .iter()
            .filter(|l| l.trade_id == t.id)
            .map(|l| {
                i.bars
                    .iter()
                    .find(|b| b.id == l.bar_id)
                    .expect("bar")
                    .weight
                    .e4()
            })
            .sum();
        assert!(chosen >= t.qty.e4(), "trade {:?} covered", t.id);
    }
}

/// Checks a plan for `i`: no bar twice, and every trade with lines covers its quantity.
fn check_plan(i: &SolveInput, plan: &Plan) {
    let mut used: Vec<BarId> = plan.lines.iter().map(|l| l.bar_id).collect();
    used.sort_by_key(|b| b.get());
    let n = used.len();
    used.dedup();
    assert_eq!(used.len(), n, "no bar twice");
    for t in i.trades.iter().filter(|t| t.qty.e4() > 0) {
        let chosen: i64 = plan
            .lines
            .iter()
            .filter(|l| l.trade_id == t.id)
            .map(|l| {
                i.bars
                    .iter()
                    .find(|b| b.id == l.bar_id)
                    .expect("bar")
                    .weight
                    .e4()
            })
            .sum();
        assert!(chosen >= t.qty.e4(), "trade {:?} covered", t.id);
    }
}

/// D3 128-bar shape (CR-048 requirement 18b): 128 bars of 30.5 to 31.5 kg and 24 trades of
/// 1 to 5 bars' worth each.
fn d3_128() -> SolveInput {
    let mut rng = SplitMix(0x0C0F_FEE0_0128);
    let bars: Vec<SolveBar> = (1..=128)
        .map(|id| {
            bar(
                id,
                305_000 + i64::try_from(rng.below(10_001)).expect("small"),
            )
        })
        .collect();
    let trades: Vec<SolveTrade> = (1..=24)
        .map(|n| {
            let count = 1 + i64::try_from(rng.below(5)).expect("small");
            let d = 1 + u8::try_from(rng.below(28)).expect("small");
            let qty = count * 300_000 + i64::try_from(rng.below(10_000)).expect("small");
            trade(n, d, i32::try_from(n).expect("small"), qty, true)
        })
        .collect();
    input(trades, bars, vec![])
}

/// Adversarial (CR-048 requirement 18c): 100 distinct weights that are all 1 more than a
/// multiple of 1,000 (so their GCD is 1) and a target that is a multiple of 1,000. Every
/// subset of k bars sums to k mod 1,000, so no subset has zero excess.
fn coprime_no_zero() -> SolveInput {
    let weights: Vec<i64> = (0..100).map(|i| 300_001 + 1_000 * (i * 37 % 100)).collect();
    let total: i64 = weights.iter().sum();
    input(
        vec![trade(1, 28, 1, total / 2 / 1_000 * 1_000, true)],
        bars_of(&weights),
        vec![],
    )
}

/// 2x the observed real peaks (D3; CR-048 requirement 18c): one delivery of 120 bars totalling
/// about 3,764 kg, and 24 open serials each asking for 3 to 5 bars' worth.
fn peaks_2x() -> SolveInput {
    let mut rng = SplitMix(0x0C0F_FEE0_3764);
    let bars: Vec<SolveBar> = (1..=120)
        .map(|id| {
            bar(
                id,
                308_667 + i64::try_from(rng.below(10_001)).expect("small"),
            )
        })
        .collect();
    let trades: Vec<SolveTrade> = (1..=24)
        .map(|n| {
            let d = 1 + u8::try_from(rng.below(28)).expect("small");
            let count = 3 + i64::try_from(rng.below(3)).expect("small");
            let qty = count * 310_000 + i64::try_from(rng.below(10_000)).expect("small");
            trade(n, d, i32::try_from(n).expect("small"), qty, true)
        })
        .collect();
    input(trades, bars, vec![])
}

#[test]
fn solve_d3_shapes_no_review() {
    for (name, i) in [("d3_128", d3_128()), ("ref_120x24", ref_120x24())] {
        let plan = run(&i).expect(name);
        assert!(!plan.needs_review, "{name} tripped the work cap");
        assert_eq!(Ok(plan.clone()), chained(&i), "{name}");
        check_plan(&i, &plan);
    }
    let i = d3_128();
    assert_eq!(i.bars.len(), 128);
    assert!(!run(&i).expect("d3_128").lines.is_empty());
}

#[test]
fn solve_adversarial_and_2x_peaks_no_review() {
    let peaks = peaks_2x();
    let supply: i64 = peaks.bars.iter().map(|b| b.weight.e4()).sum();
    assert!(
        (37_000_000..=38_300_000).contains(&supply),
        "about 3,764 kg: {supply}"
    );
    assert_eq!(peaks.trades.len(), 24);
    for (name, i) in [
        ("long_search", long_search()),
        ("coprime_no_zero", coprime_no_zero()),
        ("peaks_2x", peaks),
    ] {
        let plan = run(&i).expect(name);
        assert!(!plan.needs_review, "{name} tripped the work cap");
        assert_eq!(Ok(plan.clone()), chained(&i), "{name}");
        check_plan(&i, &plan);
    }

    // No zero-excess subset exists, so the exact answer carries some excess.
    let i = coprime_no_zero();
    let plan = run(&i).expect("coprime");
    let chosen: i64 = plan
        .lines
        .iter()
        .map(|l| {
            i.bars
                .iter()
                .find(|b| b.id == l.bar_id)
                .expect("bar")
                .weight
                .e4()
        })
        .sum();
    assert!(chosen > i.trades[0].qty.e4());
}

#[test]
fn solve_same_output_cancel_set_and_clear() {
    let bump = Bump::new();
    for i in [gc04a(), ref_120x24(), long_search()] {
        let clear = solve(&i, &AtomicBool::new(false), &bump);
        let set = solve(&i, &AtomicBool::new(true), &bump);
        assert!(clear.is_ok());
        assert_eq!(clear, set, "the cancel flag is never read");
        assert_eq!(run(&i), clear, "repeated runs agree");
        assert_eq!(Solver::new().solve(&i), clear, "Solver agrees");
    }
}

#[test]
fn solve_needs_review_propagates_to_plan() {
    let i = ref_120x24();
    let exact = solve_with(&i, toolaah_alloc_engine::least_excess::WORK_CAP).expect("solves");
    assert!(!exact.needs_review);
    assert_eq!(Ok(exact), run(&i));

    // A tiny cap trips on some trade: still a valid plan, flagged, never an error.
    let flagged = solve_with(&i, 50).expect("a capped solve still solves");
    assert!(flagged.needs_review);
    check_plan(&i, &flagged);

    // Errors are unchanged by the cap.
    let many = input(vec![], (0..129).map(|n| bar(n, 1)).collect(), vec![]);
    assert_eq!(solve_with(&many, 0), Err(SolveErr::TooMany(129)));
}
