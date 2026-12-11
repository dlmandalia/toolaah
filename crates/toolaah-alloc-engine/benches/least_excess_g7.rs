//! CR-048 G7 bench for M11 `solve` (ADR-012-m11 items 4, 9 and 10; 04-lld/01-budgets-pure M11).
//!
//! Times the free `solve` in release over the adversarial set, 2x the observed real peaks and
//! the GCD = 1 worst case (which takes the `Halves` path), and prints p50 / p99 / p99.9 per
//! shape, the least work cap each shape needs, `WORK_CAP` and the peak scratch bytes. Exits
//! non-zero when any p99 is over 50 ms, any shape trips the cap, or the scratch passes 16 MiB.
//! Timing lives only here: the engine has no clock.
//!
//! Run: `cargo bench -p toolaah-alloc-engine --bench least_excess_g7`.

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use bumpalo::Bump;
use toolaah_alloc_engine::least_excess::{
    Rebuild, WORK_CAP, least_excess_with, thread_scratch_bytes,
};
use toolaah_alloc_engine::solve::{solve, solve_with};
use toolaah_ports::{IstDate, PriceState, Side, SolveBar, SolveInput, SolveTrade};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

/// G7 bar: p99 at most 50 ms (ADR-012-m11 item 4).
const P99_BUDGET: Duration = Duration::from_millis(50);
/// M11 scratch budget (04-lld/01-budgets-pure M11).
const SCRATCH_BYTES: usize = 16 * 1024 * 1024;
const WARM_UP: usize = 20;
const SAMPLES: usize = 1_000;

/// splitmix64, copied from `tests/solve` (bench and test binaries cannot share code).
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> i64 {
        i64::try_from(self.next() % n).expect("small")
    }
}

fn trade(id: i64, day: u8, qty: i64) -> SolveTrade {
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(7),
        IstDate {
            year: 2026,
            month: 11,
            day,
        },
        i32::try_from(id).expect("small"),
        Qty::from_e4(qty),
        PriceState::OpenPriced,
    )
}

fn bars_of(weights: &[i64]) -> Vec<SolveBar> {
    weights
        .iter()
        .zip(1..)
        .map(|(&w, id)| SolveBar::new(BarId::new(id), Qty::from_e4(w)))
        .collect()
}

fn input(trades: Vec<SolveTrade>, bars: Vec<SolveBar>) -> SolveInput {
    let mut i = SolveInput::default();
    i.trades = trades;
    i.bars = bars;
    i
}

/// Adversarial: 100 distinct even weights and an odd target near half the total, so no subset
/// has zero excess (`long_search` in `tests/solve`).
fn long_search() -> SolveInput {
    let weights: Vec<i64> = (0..100).map(|i| 300_000 + 2 * i).collect();
    let total: i64 = weights.iter().sum();
    input(vec![trade(1, 28, (total / 2) | 1)], bars_of(&weights))
}

/// Adversarial: 100 distinct weights, each 1 more than a multiple of 1,000 (GCD 1), and a
/// target that is a multiple of 1,000, so no subset has zero excess (`coprime_no_zero`).
fn coprime_no_zero() -> SolveInput {
    let weights: Vec<i64> = (0..100).map(|i| 300_001 + 1_000 * (i * 37 % 100)).collect();
    let total: i64 = weights.iter().sum();
    input(
        vec![trade(1, 28, total / 2 / 1_000 * 1_000)],
        bars_of(&weights),
    )
}

/// 2x real peaks: 120 bars totalling about 3,764 kg and 24 open serials (`peaks_2x`).
fn peaks_2x() -> SolveInput {
    let mut rng = SplitMix(0x0C0F_FEE0_3764);
    let weights: Vec<i64> = (0..120).map(|_| 308_667 + rng.below(10_001)).collect();
    let trades = (1..=24)
        .map(|n| {
            let day = 1 + u8::try_from(rng.below(28)).expect("small");
            let count = 3 + rng.below(3);
            trade(n, day, count * 310_000 + rng.below(10_000))
        })
        .collect();
    input(trades, bars_of(&weights))
}

/// CR-044 reference: 120 bars of 31 kg +- 0.5 kg and 24 trades of 1 to 5 bars' worth
/// (`ref_120x24`).
fn ref_120x24() -> SolveInput {
    let mut rng = SplitMix(0x0C0F_FEE0_0044);
    let weights: Vec<i64> = (0..120).map(|_| 305_000 + rng.below(10_001)).collect();
    let trades = (1..=24)
        .map(|n| {
            let count = 1 + rng.below(5);
            let day = 1 + u8::try_from(rng.below(28)).expect("small");
            trade(n, day, count * 310_000)
        })
        .collect();
    input(trades, bars_of(&weights))
}

/// GCD = 1 worst case: 128 bars of 31 to 37 kg and a 4,200 kg target (`gcd1_worst` in
/// `tests/least_excess`). Its u8 array would be about 42 MB, so `Auto` takes `Halves`.
fn gcd1_worst() -> SolveInput {
    let mut rng = SplitMix(0x0C0F_FEE0_0048);
    let weights: Vec<i64> = (0..128).map(|_| 310_000 + rng.below(60_001)).collect();
    input(vec![trade(1, 28, 42_000_000)], bars_of(&weights))
}

/// The least cap at which `solve_with` does not flag the plan.
fn least_cap(i: &SolveInput) -> u64 {
    let (mut lo, mut hi) = (0u64, WORK_CAP);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if solve_with(i, mid).expect("solves").needs_review {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The `q` quantile of sorted samples (nearest rank).
fn quantile(sorted: &[Duration], q: f64) -> Duration {
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

#[expect(
    clippy::disallowed_methods,
    reason = "G7 timing lives only in this bench; the engine itself has no clock (ADR-012-m11)"
)]
fn time_solve(i: &SolveInput) -> Vec<Duration> {
    let cancel = AtomicBool::new(false);
    let mut bump = Bump::with_capacity(8 * 1024 * 1024);
    for _ in 0..WARM_UP {
        solve(i, &cancel, &bump).expect("solves");
        bump.reset();
    }
    let mut samples: Vec<Duration> = (0..SAMPLES)
        .map(|_| {
            let start = Instant::now();
            let plan = solve(i, &cancel, &bump);
            let took = start.elapsed();
            assert!(!plan.expect("solves").needs_review);
            bump.reset();
            took
        })
        .collect();
    samples.sort();
    samples
}

fn main() -> ExitCode {
    let mut ok = true;
    println!("least_excess_g7: WORK_CAP = {WORK_CAP} work units per least_excess call");
    println!("least_excess_g7: {SAMPLES} timed solves per shape after {WARM_UP} warm-up");

    // The GCD = 1 worst case gives the same answer on both reconstruction paths. Forced
    // LastItem goes over 16 MiB, so it runs on its own thread with its own scratch.
    let worst = gcd1_worst();
    let (qty, bars) = (worst.trades[0].qty, worst.bars.clone());
    let (halves, last_item) = thread::spawn(move || {
        (
            least_excess_with(qty, &bars, WORK_CAP, Rebuild::Halves).expect("solves"),
            least_excess_with(qty, &bars, WORK_CAP, Rebuild::LastItem).expect("solves"),
        )
    })
    .join()
    .expect("joins");
    let same = halves == last_item && !halves.needs_review;
    println!(
        "least_excess_g7: gcd1_worst Halves == LastItem: {same} ({} bars, excess {} e4)",
        halves.bars.len(),
        halves.excess.e4()
    );
    ok &= same;

    let shapes = [
        ("adversarial/long_search", long_search()),
        ("adversarial/coprime_no_zero", coprime_no_zero()),
        ("peaks_2x/120x3764kg_24_serials", peaks_2x()),
        ("peaks_2x/ref_120x24", ref_120x24()),
        ("gcd1_worst/128x4200kg_halves", worst),
    ];
    println!(
        "{:<34} {:>10} {:>10} {:>10} {:>14}",
        "shape", "p50 ms", "p99 ms", "p99.9 ms", "least cap"
    );
    for (name, i) in &shapes {
        let samples = time_solve(i);
        let (p50, p99, p999) = (
            quantile(&samples, 0.50),
            quantile(&samples, 0.99),
            quantile(&samples, 0.999),
        );
        let cap = least_cap(i);
        println!(
            "{:<34} {:>10.3} {:>10.3} {:>10.3} {:>14}",
            name,
            p50.as_secs_f64() * 1e3,
            p99.as_secs_f64() * 1e3,
            p999.as_secs_f64() * 1e3,
            cap
        );
        if p99 > P99_BUDGET {
            println!("least_excess_g7: FAIL {name}: p99 over 50 ms");
            ok = false;
        }
    }

    let peak = thread_scratch_bytes();
    println!("least_excess_g7: peak scratch bytes = {peak} (budget {SCRATCH_BYTES})");
    ok &= peak <= SCRATCH_BYTES;

    if ok {
        println!("least_excess_g7: PASS");
        ExitCode::SUCCESS
    } else {
        println!("least_excess_g7: FAIL");
        ExitCode::FAILURE
    }
}
