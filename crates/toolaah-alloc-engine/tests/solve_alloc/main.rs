//! CR-041 heap-block gate for M11 `solve`: at most 1 heap block per warm solve, the returned
//! `Plan.lines` (04-lld/01-budgets-pure M11; 03-hld-modules §2 M11).
//! Its own binary because the dhat global allocator applies to the whole test binary.

use std::sync::atomic::AtomicBool;

use bumpalo::Bump;
use toolaah_alloc_engine::solve::{Solver, solve};
use toolaah_ports::{
    AllocEngine, IstDate, PlanLine, PriceState, Side, SolveBar, SolveInput, SolveTrade,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const SEED: u64 = 0x0C0F_FEE0_0041;
const WEIGHT: i64 = 300_000;
const WARM_UP: usize = 3;
const WARM_SOLVES: usize = 12;

/// splitmix64: a small fixed-seed PRNG, so the input is the same on every run.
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

/// 100 equal bars with shuffled ids, 2 to 8 trades in shuffled FIFO order, a valid pin on the
/// first trade and an unpriced last trade. Every priced qty is an exact multiple of the bar
/// weight and the total fits in 100 bars, so the search ends at once with zero excess.
fn seeded_input() -> SolveInput {
    let mut rng = SplitMix(SEED);
    let mut bars: Vec<SolveBar> = (0..100)
        .map(|n| SolveBar::new(BarId::new(1_000 + n), Qty::from_e4(WEIGHT)))
        .collect();
    for at in (1..bars.len()).rev() {
        let other = usize::try_from(rng.below(at as u64 + 1)).unwrap();
        bars.swap(at, other);
    }
    let count = 2 + rng.below(7);
    let trades: Vec<SolveTrade> = (0..count)
        .map(|n| {
            let priced = n + 1 < count;
            let state = if priced {
                PriceState::OpenPriced
            } else {
                PriceState::OpenUnpriced
            };
            let day = IstDate {
                year: 2026,
                month: 11,
                day: 1 + u8::try_from(rng.below(28)).unwrap(),
            };
            SolveTrade::new(
                TradeId::new(i64::try_from(n).unwrap() + 1),
                Side::Sell,
                LegalEntityId::new(7),
                day,
                i32::try_from(rng.below(1_000)).unwrap(),
                Qty::from_e4(WEIGHT * (1 + i64::try_from(rng.below(10)).unwrap())),
                state,
            )
        })
        .collect();
    let pins = vec![PlanLine::new(bars[0].id, trades[0].id, true)];
    let mut input = SolveInput::default();
    input.trades = trades;
    input.bars = bars;
    input.pins = pins;
    input
}

#[test]
fn solve_alloc_le_1_block_per_warm_solve() {
    let _profiler = dhat::Profiler::builder().testing().build();
    let input = seeded_input();
    let cancel = AtomicBool::new(false);

    let mut bump = Bump::with_capacity(8 * 1024 * 1024);
    for _ in 0..WARM_UP {
        dhat::assert!(solve(&input, &cancel, &bump).is_ok());
        bump.reset();
    }
    for _ in 0..WARM_SOLVES {
        let before = dhat::HeapStats::get().total_blocks;
        let plan = solve(&input, &cancel, &bump);
        let blocks = dhat::HeapStats::get().total_blocks - before;
        dhat::assert!(plan.is_ok());
        dhat::assert!(blocks <= 1, "free solve made {} heap blocks", blocks);
        drop(plan);
        bump.reset();
    }

    let solver = Solver::new();
    let engine: &dyn AllocEngine = &solver;
    for _ in 0..WARM_UP {
        dhat::assert!(engine.solve(&input).is_ok());
    }
    for _ in 0..WARM_SOLVES {
        let before = dhat::HeapStats::get().total_blocks;
        let plan = engine.solve(&input);
        let blocks = dhat::HeapStats::get().total_blocks - before;
        dhat::assert!(plan.is_ok());
        dhat::assert!(blocks <= 1, "Solver made {} heap blocks", blocks);
    }
}
