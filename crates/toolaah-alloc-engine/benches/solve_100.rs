// U2.17 M11 alloc-engine solve bench (FR-18, FR-83, FR-84, NFR-2; 04-lld/02-w2-ops §2,
// 04-lld/01-budgets-pure M11, 04-lld/00-bench-hooks §1-2).
//
// `cargo bench -p toolaah-alloc-engine --bench solve_100` runs the smoke, the criterion
// group, the dhat memory pass and the percentile pass, printing one `GATE` line per size and
// exiting non-zero on any miss. `cargo test ... --bench solve_100` runs only the smoke and
// criterion's test mode. Inputs are built in code from one seed; nothing is read from `tests/`.
//
// Every solve goes through the crate entry point `solve(&SolveInput, &AtomicBool, &Bump)`
// (CR-041), with one reused 8 MB `Bump` per pass. Since CR-048 the solver is the exact bitset
// DP with a fixed work cap (ADR-012-m11): it never reads the cancel flag and has no
// `Deadline`, so a solve that trips the cap comes back with `Plan.needs_review`, which fails
// the gate. Gates are timed in release by `cargo bench`: the 10/50/100-bar seeded shapes take
// the amended M11 row (p50 5 / p99 20 / p99.9 50 ms); the 120x24 adversarial shape takes the
// ADR-012-m11 G7 bar (p99 and p99.9 <= 50 ms, p50 recorded only; ruling 2026-12-05 05:40 IST).

use std::collections::HashSet;
use std::hint::black_box;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use bumpalo::Bump;
use criterion::{BenchmarkId, Criterion};
use toolaah_alloc_engine::solve::solve;
use toolaah_ports::{
    IstDate, Plan, PlanLine, PriceState, Side, SolveBar, SolveErr, SolveInput, SolveTrade,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// The one seed every input comes from.
const SEED: u64 = 0x0A11_0C00_2017_0100;
/// Inputs benched: 10 / 50 / 100 bars x 1-8 trades (04-lld/02-w2-ops §2), and the D3 sizing
/// ruling case of 120 bars x 24 open serials (evidence/U2.17/defects.md D3).
const SHAPES: [Shape; 4] = [
    Shape::seeded("10", 10),
    Shape::seeded("50", 50),
    Shape::seeded("100", 100),
    // A 120-bar delivery of at most 3,800 kg (31 kg +- 0.5 kg bars, <= 3,780 kg) against
    // 24 priced serials of one party, each asking for 1-5 bars (D3 ruling 2026-12-04).
    Shape {
        label: "120x24",
        bars: 120,
        priced: Some(24),
        bar_kg: 31,
        trade_bars_max: Some(5),
        gate: G7,
    },
];
/// Standard seeded shapes: 04-lld/01-budgets-pure M11 as amended by CR-048.
const LLD_ROW: Gate = Gate {
    p50_max: Some(Duration::from_millis(5)),
    p99_max: Duration::from_millis(20),
    p999_max: Duration::from_millis(50),
};
/// G7/adversarial shapes (<= 128 bars): ADR-012-m11 G7, p99 <= 50 ms; p99.9 <= 50 ms from the
/// row; p50 is printed but not gated (ruling 2026-12-05 05:40 IST).
const G7: Gate = Gate {
    p50_max: None,
    p99_max: Duration::from_millis(50),
    p999_max: Duration::from_millis(50),
};
/// One cold solve in the smoke (spec requirement 9a).
const SMOKE_MAX: Duration = Duration::from_secs(1);
const PEAK_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Heap blocks one solve may add after warm-up: only the returned `Plan.lines` buffer.
const ALLOCS_PER_ITER_MAX: u64 = 1;
/// The caller's reused Bump chunk (04-lld/01-budgets-pure M11).
const BUMP_BYTES: usize = 8 * 1024 * 1024;
/// Timed solves per size and warm-up solves before them (04-lld/00-bench-hooks §1).
const N: usize = 1_000;
const WARMUP: usize = 50;
/// Warm-up solves, then counted solves, in the dhat pass.
const DHAT_WARMUP: usize = 10;
const DHAT_COUNTED: usize = 100;
/// Integer kg in `Qty` e4 units.
const KG: i64 = 10_000;
/// Nominal bar weight in kg, and the most bars one seeded trade asks for.
const BAR_KG: i64 = 30;
const TRADE_BARS_MAX: i64 = 4;

/// One benched input shape.
#[derive(Clone, Copy)]
struct Shape {
    /// The `BenchmarkId` parameter and `GATE` line suffix.
    label: &'static str,
    bars: usize,
    /// Priced trades; `None` draws 1-8 from the seed.
    priced: Option<i64>,
    /// Nominal bar weight in kg.
    bar_kg: i64,
    /// Most bars one trade asks for; `None` keeps demand at most a third of the bars, capped
    /// at `TRADE_BARS_MAX`.
    trade_bars_max: Option<i64>,
    /// Latency limits for this shape.
    gate: Gate,
}

/// Latency limits of one shape; `p50_max: None` records p50 without gating it.
#[derive(Clone, Copy)]
struct Gate {
    p50_max: Option<Duration>,
    p99_max: Duration,
    p999_max: Duration,
}

impl Shape {
    const fn seeded(label: &'static str, bars: usize) -> Shape {
        Shape {
            label,
            bars,
            priced: None,
            bar_kg: BAR_KG,
            trade_bars_max: None,
            gate: LLD_ROW,
        }
    }
}

/// Wall-clock reading for the bench. A bench measures real elapsed time, not product time,
/// so the Clock-port rule does not apply here.
#[allow(clippy::disallowed_methods)]
fn wall_now() -> Instant {
    Instant::now()
}

/// splitmix64: a small seeded PRNG, so two runs build identical inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        let span = u64::try_from(hi - lo + 1).unwrap_or(1);
        lo + i64::try_from(self.next() % span).unwrap_or(0)
    }
}

fn day(d: u8) -> IstDate {
    IstDate {
        year: 2026,
        month: 11,
        day: d,
    }
}

/// Seeded input of `shape`: its priced trades (1-8 drawn from the seed unless fixed) on both
/// sides and two legal cos, one `OPEN_UNPRICED` trade, and one pin on a valid bar/trade pair.
/// Demand is bounded by the shape, and a draw is redrawn only when it is `Infeasible`, so the
/// input is feasible and any other solver error still reaches the gates.
fn seeded_input(shape: Shape) -> SolveInput {
    let mut rng = Rng(SEED.wrapping_add(shape.bars as u64));
    let bump = Bump::with_capacity(BUMP_BYTES);
    loop {
        let input = draw_input(shape, &mut rng);
        let result = solve(&input, &AtomicBool::new(false), &bump);
        if result != Err(SolveErr::Infeasible) {
            return input;
        }
    }
}

fn draw_input(shape: Shape, rng: &mut Rng) -> SolveInput {
    let Shape { bars, bar_kg, .. } = shape;
    let mut input = SolveInput::default();
    for i in 0..bars {
        // A `bar_kg` bar, +-0.5 kg, at 0.1 g resolution.
        let weight = rng.range(bar_kg * KG - KG / 2, bar_kg * KG + KG / 2);
        input.bars.push(SolveBar::new(
            BarId::new(i64::try_from(i).unwrap_or(0) + 1),
            Qty::from_e4(weight),
        ));
    }
    let priced = shape.priced.unwrap_or_else(|| rng.range(1, 8));
    // Bars per trade: at most a third of the bars over all priced trades, unless fixed.
    let most = shape.trade_bars_max.unwrap_or_else(|| {
        (i64::try_from(bars).unwrap_or(0) / (3 * priced)).clamp(1, TRADE_BARS_MAX)
    });
    for i in 0..=priced {
        let unpriced = i == priced;
        let side = if unpriced {
            Side::Sell
        } else if i == 0 || rng.next().is_multiple_of(2) {
            Side::Buy
        } else {
            Side::Sell
        };
        let state = if unpriced {
            PriceState::OpenUnpriced
        } else {
            PriceState::OpenPriced
        };
        input.trades.push(SolveTrade::new(
            TradeId::new(1_000 + i),
            side,
            LegalEntityId::new(1 + i % 2),
            day(u8::try_from(rng.range(1, 28)).unwrap_or(1)),
            i32::try_from(i).unwrap_or(0) + 1,
            Qty::from_e4(rng.range(1, most) * bar_kg * KG + rng.range(-KG / 2, KG / 2)),
            state,
        ));
    }
    // The first trade is priced and bar 1 has weight above zero, so the pin is valid.
    input
        .pins
        .push(PlanLine::new(BarId::new(1), TradeId::new(1_000), true));
    input
}

/// GC-04a-shaped case: 6 bars, 4 trades, both sides, legal cos 1 and 2, one pin.
///
/// Bars (kg): B101=10, B102=7, B103=5, B104=4, B105=3, B106=12.
/// Trades: T1 buy  LE1 2026-11-02 #1 12 kg priced
///         T2 sell LE2 2026-11-01 #5  9 kg priced
///         T3 buy  LE1 2026-11-01 #7 15 kg priced, pin B106 -> T3
///         T4 sell LE2 2026-10-30 #1  4 kg OPEN_UNPRICED
///
/// Derivation:
/// - FR-84: the pin B106 -> T3 is valid, so it is kept and T3 still needs 15 - 12 = 3 kg.
///   Free bars: B101 10, B102 7, B103 5, B104 4, B105 3.
/// - FR-82: T4 is unpriced and gets nothing, even though it is the oldest trade.
/// - FR-18 FIFO by (trade_day, serial): T2 (11-01 #5), T3 (11-01 #7), T1 (11-02 #1).
/// - FR-83 least excess: T2 needs 9: B103+B104 = 9 is the only exact cover (B101 alone
///   leaves 1). T3 needs 3: B105 = 3 exact, the only one left. T1 needs 12 from B101, B102:
///   only B101+B102 = 17 covers (excess 5).
/// - Excess per legal co: LE2 0; LE1 0 (T3) + 5 (T1) = 5. Filling T1 first (no FIFO) would
///   take B102+B103 = 12 and change T2's and T3's bars; first fit would give T2 B101.
fn gc04a_case() -> (SolveInput, Vec<PlanLine>) {
    let bar = |id, kg| SolveBar::new(BarId::new(id), Qty::from_e4(kg * KG));
    let trade = |id, side, le, d, serial, kg, state| {
        SolveTrade::new(
            TradeId::new(id),
            side,
            LegalEntityId::new(le),
            d,
            serial,
            Qty::from_e4(kg * KG),
            state,
        )
    };
    let p = PriceState::OpenPriced;
    let mut input = SolveInput::default();
    input.bars = vec![
        bar(101, 10),
        bar(102, 7),
        bar(103, 5),
        bar(104, 4),
        bar(105, 3),
        bar(106, 12),
    ];
    input.trades = vec![
        trade(1, Side::Buy, 1, day(2), 1, 12, p),
        trade(2, Side::Sell, 2, day(1), 5, 9, p),
        trade(3, Side::Buy, 1, day(1), 7, 15, p),
        trade(
            4,
            Side::Sell,
            2,
            IstDate {
                year: 2026,
                month: 10,
                day: 30,
            },
            1,
            4,
            PriceState::OpenUnpriced,
        ),
    ];
    input.pins = vec![PlanLine::new(BarId::new(106), TradeId::new(3), true)];
    let line = |b, t, pinned| PlanLine::new(BarId::new(b), TradeId::new(t), pinned);
    let expected = vec![
        line(106, 3, true),
        line(103, 2, false),
        line(104, 2, false),
        line(105, 3, false),
        line(101, 1, false),
        line(102, 1, false),
    ];
    (input, expected)
}

/// Every bar at most once, ids from the input, every pin kept as pinned, no bar on an
/// unpriced trade.
fn check_plan(input: &SolveInput, plan: &Plan) -> Result<(), String> {
    let mut used = HashSet::new();
    for line in &plan.lines {
        if !used.insert(line.bar_id) {
            return Err(format!("bar {:?} used twice", line.bar_id));
        }
        if !input.bars.iter().any(|b| b.id == line.bar_id) {
            return Err(format!("bar {:?} is not in the input", line.bar_id));
        }
        let Some(trade) = input.trades.iter().find(|t| t.id == line.trade_id) else {
            return Err(format!("trade {:?} is not in the input", line.trade_id));
        };
        if trade.price_state == PriceState::OpenUnpriced {
            return Err(format!(
                "unpriced trade {:?} got bar {:?}",
                trade.id, line.bar_id
            ));
        }
    }
    for pin in &input.pins {
        if !plan
            .lines
            .contains(&PlanLine::new(pin.bar_id, pin.trade_id, true))
        {
            return Err(format!("pin {pin:?} not kept as pinned"));
        }
    }
    Ok(())
}

/// FIFO (FR-18), least excess (FR-83), pins (FR-84) and the 1 s limit on the seeded 100-bar
/// input and the GC-04a-shaped case. Panics with the reason on any miss.
fn alloc_100_bar_perf_smoke() {
    let bump = Bump::with_capacity(BUMP_BYTES);
    let cancel = AtomicBool::new(false);

    let input = seeded_input(Shape::seeded("100", 100));
    let started = wall_now();
    let result = solve(&input, &cancel, &bump);
    let took = wall_now().duration_since(started);
    let plan = match result {
        Ok(plan) => plan,
        Err(e) => panic!("alloc_100_bar_perf_smoke FAIL: 100-bar solve returned {e:?}"),
    };
    assert!(
        took <= SMOKE_MAX,
        "alloc_100_bar_perf_smoke FAIL: 100-bar solve took {took:?} > {SMOKE_MAX:?}"
    );
    assert!(
        !plan.needs_review,
        "alloc_100_bar_perf_smoke FAIL: 100-bar plan tripped the work cap (needs_review)"
    );
    if let Err(why) = check_plan(&input, &plan) {
        panic!("alloc_100_bar_perf_smoke FAIL: 100-bar plan invalid: {why}");
    }

    let (gc, expected) = gc04a_case();
    let got = match solve(&gc, &cancel, &bump) {
        Ok(plan) => plan,
        Err(e) => panic!("alloc_100_bar_perf_smoke FAIL: GC-04a-shaped solve returned {e:?}"),
    };
    let key = |l: &PlanLine| (l.bar_id, l.trade_id, l.pinned);
    let got_set: HashSet<_> = got.lines.iter().map(key).collect();
    let want_set: HashSet<_> = expected.iter().map(key).collect();
    assert!(
        got.lines.len() == got_set.len() && got_set == want_set,
        "alloc_100_bar_perf_smoke FAIL: GC-04a-shaped plan {:?}, expected {expected:?}",
        got.lines
    );
    println!("alloc_100_bar_perf_smoke PASS");
}

fn inputs() -> Vec<(Shape, SolveInput)> {
    SHAPES
        .iter()
        .map(|&shape| (shape, seeded_input(shape)))
        .collect()
}

/// Criterion group: shape label as the parameter; inputs built outside the timed closure.
fn bench_alloc_engine_solve(c: &mut Criterion, inputs: &[(Shape, SolveInput)]) {
    let mut group = c.benchmark_group("bench_alloc_engine_solve");
    let cancel = AtomicBool::new(false);
    let mut bump = Bump::with_capacity(BUMP_BYTES);
    for (shape, input) in inputs {
        let bars = shape.label;
        group.bench_with_input(BenchmarkId::from_parameter(bars), input, |b, input| {
            b.iter(|| {
                let plan = solve(black_box(input), &cancel, &bump);
                bump.reset();
                black_box(plan)
            });
        });
    }
    group.finish();
}

/// Nearest-rank percentile of sorted samples: the ceil(p/1000 * n)-th smallest, `p` in
/// thousandths.
fn nearest_rank(sorted: &[Duration], p: usize) -> Duration {
    let rank = (p * sorted.len()).div_ceil(1_000).max(1);
    sorted.get(rank - 1).copied().unwrap_or(Duration::MAX)
}

fn ms(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1_000.0)
}

/// Peak heap and per-solve blocks for one input under dhat.
struct MemoryGate {
    peak_bytes: usize,
    allocs_per_iter: Option<u64>,
    error: Option<SolveErr>,
    needs_review: bool,
}

/// The dhat pass on the 100-bar input: peak heap from Bump creation through the solves, and
/// the heap blocks each solve adds after warm-up (the same on every solve, or `None`). It runs
/// on a fresh thread, so the solver's per-thread DP scratch is grown inside the profiled
/// window and counts toward the peak.
fn memory_pass(input: &SolveInput) -> MemoryGate {
    thread::scope(|s| s.spawn(|| memory_pass_on_this_thread(input)).join())
        .unwrap_or_else(|_| panic!("dhat memory pass panicked"))
}

fn memory_pass_on_this_thread(input: &SolveInput) -> MemoryGate {
    let profiler = dhat::Profiler::builder().testing().build();
    let cancel = AtomicBool::new(false);
    let mut bump = Bump::with_capacity(BUMP_BYTES);
    let mut error = None;
    let mut needs_review = false;
    let mut deltas = Vec::with_capacity(DHAT_COUNTED);
    for i in 0..DHAT_WARMUP + DHAT_COUNTED {
        let before = dhat::HeapStats::get().total_blocks;
        let result = solve(input, &cancel, &bump);
        bump.reset();
        let after = dhat::HeapStats::get().total_blocks;
        match result {
            Ok(plan) => {
                needs_review |= plan.needs_review;
                drop(black_box(plan));
            }
            Err(e) => error = error.or(Some(e)),
        }
        if i >= DHAT_WARMUP {
            deltas.push(after - before);
        }
    }
    let peak_bytes = dhat::HeapStats::get().max_bytes;
    drop(bump);
    drop(profiler);
    let first = deltas.first().copied();
    let allocs_per_iter = first.filter(|&d| deltas.iter().all(|&x| x == d));
    MemoryGate {
        peak_bytes,
        allocs_per_iter,
        error,
        needs_review,
    }
}

/// Warm-up, then `N` timed solves; prints the `GATE` line and returns whether it passed.
fn percentile_gate(shape: Shape, input: &SolveInput, memory: Option<&MemoryGate>) -> bool {
    let Shape { label, gate, .. } = shape;
    let cancel = AtomicBool::new(false);
    let mut bump = Bump::with_capacity(BUMP_BYTES);
    let mut samples = Vec::with_capacity(N);
    let mut error = memory.and_then(|m| m.error);
    let mut needs_review = memory.is_some_and(|m| m.needs_review);
    for i in 0..WARMUP + N {
        let started = wall_now();
        let result = solve(input, &cancel, &bump);
        bump.reset();
        let took = wall_now().duration_since(started);
        match &result {
            Ok(plan) => needs_review |= plan.needs_review,
            Err(e) => error = error.or(Some(*e)),
        }
        drop(black_box(result));
        if i >= WARMUP {
            samples.push(took);
        }
    }
    samples.sort_unstable();
    let (p50, p99, p999) = (
        nearest_rank(&samples, 500),
        nearest_rank(&samples, 990),
        nearest_rank(&samples, 999),
    );
    let mut pass = error.is_none()
        && !needs_review
        && gate.p50_max.is_none_or(|max| p50 <= max)
        && p99 <= gate.p99_max
        && p999 <= gate.p999_max;
    let (peak, allocs) = match memory {
        Some(m) => {
            pass &= m.peak_bytes <= PEAK_MAX_BYTES
                && m.allocs_per_iter.is_some_and(|k| k <= ALLOCS_PER_ITER_MAX);
            let mb = format!("{:.2}", m.peak_bytes as f64 / (1024.0 * 1024.0));
            let k = m
                .allocs_per_iter
                .map_or_else(|| "varies".to_owned(), |k| k.to_string());
            (mb, k)
        }
        None => ("-".to_owned(), "-".to_owned()),
    };
    println!(
        "GATE bench_alloc_engine_solve/{label} n={} p50={} p99={} p999={} peak_mb={peak} \
         allocs_per_iter={allocs} {}",
        samples.len(),
        ms(p50),
        ms(p99),
        ms(p999),
        if pass { "PASS" } else { "FAIL" }
    );
    if gate.p50_max.is_none() {
        println!(
            "  G7 gate: p99 and p99.9 <= {} ms; p50 recorded, not gated",
            ms(gate.p99_max)
        );
    }
    if let Some(e) = error {
        println!("  solve error: {e:?}");
    }
    if needs_review {
        println!("  plan needs_review: the work cap tripped");
    }
    pass
}

fn main() -> ExitCode {
    alloc_100_bar_perf_smoke();
    let bench_mode = std::env::args().any(|a| a == "--bench");
    let inputs = inputs();

    let mut c = Criterion::default().configure_from_args();
    bench_alloc_engine_solve(&mut c, &inputs);
    c.final_summary();
    if !bench_mode {
        return ExitCode::SUCCESS;
    }

    let memory = inputs
        .iter()
        .find(|(shape, _)| shape.label == "100")
        .map(|(_, input)| memory_pass(input));
    let mut pass = true;
    for (shape, input) in &inputs {
        let mem = memory.as_ref().filter(|_| shape.label == "100");
        pass &= percentile_gate(*shape, input, mem);
    }
    if pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
