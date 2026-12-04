//! U1.21 tests for `least_excess` (FR-83, AT-FR-83-a / GC-04a; 04-lld/01-budgets-pure M11),
//! and CR-048 tests for the exact bitset DP that replaced the branch-and-bound (ADR-012-m11).
//! Every test name contains `least_excess`, so `-E 'test(/least_excess/)'` selects them all.

use std::sync::atomic::AtomicBool;

use bumpalo::Bump;
use proptest::collection::vec;
use proptest::prelude::*;
use toolaah_alloc_engine::least_excess::{
    LeastExcess, Rebuild, WORK_CAP, least_excess, least_excess_with, thread_scratch_bytes,
};
use toolaah_ports::{
    AllocEngine, IstDate, MockAllocEngine, Plan, PlanLine, PriceState, Side, SolveBar, SolveErr,
    SolveInput, SolveTrade, UtcTime,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

/// The signature the integrator binds `least_excess` to.
type LeastExcessFn = fn(Qty, &[SolveBar], &AtomicBool, &Bump) -> Result<LeastExcess, SolveErr>;

/// Builds bars with ids 1.. in input order from e4 weights.
fn bars_of(weights: &[i64]) -> Vec<SolveBar> {
    weights
        .iter()
        .zip(1..)
        .map(|(&w, id)| SolveBar::new(BarId::new(id), Qty::from_e4(w)))
        .collect()
}

/// Runs `least_excess` with a clear flag and a fresh arena.
fn run(qty: i64, bars: &[SolveBar]) -> Result<LeastExcess, SolveErr> {
    let cancel = AtomicBool::new(false);
    let bump = Bump::new();
    least_excess(Qty::from_e4(qty), bars, &cancel, &bump)
}

/// Brute-force reference (requirement 4): tries every subset of positive-weight bars and keeps
/// the smallest (excess, bar count, ascending input positions). Only for 16 bars or fewer.
fn brute(qty: i64, bars: &[SolveBar]) -> Result<(Vec<BarId>, i64), SolveErr> {
    assert!(bars.len() <= 16, "brute force is only for 16 bars or fewer");
    let need = i128::from(qty);
    if need <= 0 {
        return Ok((Vec::new(), 0));
    }
    let positive: Vec<usize> = (0..bars.len())
        .filter(|&i| bars[i].weight.e4() > 0)
        .collect();
    let mut best: Option<(i128, usize, Vec<usize>)> = None;
    for mask in 1u32..(1u32 << positive.len()) {
        let picked: Vec<usize> = positive
            .iter()
            .enumerate()
            .filter(|(bit, _)| mask & (1 << bit) != 0)
            .map(|(_, &pos)| pos)
            .collect();
        let sum: i128 = picked
            .iter()
            .map(|&p| i128::from(bars[p].weight.e4()))
            .sum();
        if sum < need {
            continue;
        }
        let key = (sum - need, picked.len(), picked);
        if best.as_ref().is_none_or(|b| key < *b) {
            best = Some(key);
        }
    }
    match best {
        None => Err(SolveErr::Infeasible),
        Some((excess, _, picked)) => Ok((
            picked.iter().map(|&p| bars[p].id).collect(),
            i64::try_from(excess).map_err(|_| SolveErr::Infeasible)?,
        )),
    }
}

/// Oracle (CR-048 requirement 18a): the U1.21 depth-first branch-and-bound `least_excess`
/// as it was before ADR-012-m11, without the cancel flag. Include before exclude, keep only
/// strictly better (excess, count), stop at a zero-excess set of the fewest possible bars.
fn oracle(qty: i64, bars: &[SolveBar]) -> Result<(Vec<BarId>, i64), SolveErr> {
    struct Search<'a> {
        weights: &'a [i128],
        rest: &'a [i128],
        need: i128,
        min_count: usize,
        best: Option<(i128, usize, u128)>,
        done: bool,
    }
    impl Search<'_> {
        fn visit(&mut self, at: usize, sum: i128, count: usize, picked: u128) {
            if sum >= self.need {
                let excess = sum - self.need;
                if self.best.is_some_and(|(e, c, _)| (excess, count) >= (e, c)) {
                    return;
                }
                self.best = Some((excess, count, picked));
                self.done = excess == 0 && count == self.min_count;
                return;
            }
            if at == self.weights.len() || sum + self.rest[at] < self.need {
                return;
            }
            self.visit(
                at + 1,
                sum + self.weights[at],
                count + 1,
                picked | (1 << at),
            );
            if !self.done {
                self.visit(at + 1, sum, count, picked);
            }
        }
    }

    if bars.len() > 128 {
        return Err(SolveErr::TooMany(u32::try_from(bars.len()).unwrap()));
    }
    let need = i128::from(qty);
    if need <= 0 {
        return Ok((Vec::new(), 0));
    }
    let positive: Vec<&SolveBar> = bars.iter().filter(|b| b.weight.e4() > 0).collect();
    let weights: Vec<i128> = positive.iter().map(|b| i128::from(b.weight.e4())).collect();
    let mut rest = vec![0i128; weights.len()];
    let mut total = 0i128;
    for at in (0..weights.len()).rev() {
        total += weights[at];
        rest[at] = total;
    }
    if total < need {
        return Err(SolveErr::Infeasible);
    }
    let mut heaviest = weights.clone();
    heaviest.sort_unstable_by(|a, b| b.cmp(a));
    let (mut covered, mut min_count) = (0i128, 0usize);
    for w in &heaviest {
        if covered >= need {
            break;
        }
        covered += w;
        min_count += 1;
    }
    let mut search = Search {
        weights: &weights,
        rest: &rest,
        need,
        min_count,
        best: None,
        done: false,
    };
    search.visit(0, 0, 0, 0);
    let (excess, _, picked) = search.best.unwrap();
    Ok((
        (0..positive.len())
            .filter(|at| (picked >> at) & 1 == 1)
            .map(|at| positive[at].id)
            .collect(),
        i64::try_from(excess).unwrap(),
    ))
}

/// Runs the seam with the production cap and a forced reconstruction path.
fn forced(qty: i64, bars: &[SolveBar], rebuild: Rebuild) -> Result<LeastExcess, SolveErr> {
    least_excess_with(Qty::from_e4(qty), bars, WORK_CAP, rebuild)
}

/// Greatest common divisor of the target and every positive weight (ADR-012-m11 item 5a).
fn gcd_of(qty: i64, bars: &[SolveBar]) -> u64 {
    fn gcd(a: u64, b: u64) -> u64 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    bars.iter()
        .map(|b| b.weight.e4())
        .filter(|&w| w > 0)
        .fold(qty.unsigned_abs(), |g, w| gcd(g, w.unsigned_abs()))
}

/// splitmix64: a small fixed-seed PRNG, copied from `tests/solve` (test binaries cannot share
/// code).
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
        i64::try_from(self.next() % n).unwrap()
    }
}

/// G7 worst case (ADR-012-m11 item 10): the largest D3 shape, 128 bars of 31 to 37 kg and a
/// 4,200 kg target, with weights chosen so the GCD is 1 and no scaling is possible.
fn gcd1_worst() -> (i64, Vec<SolveBar>) {
    let mut rng = SplitMix(0x0C0F_FEE0_0048);
    let weights: Vec<i64> = (0..128).map(|_| 310_000 + rng.below(60_001)).collect();
    (42_000_000, bars_of(&weights))
}

/// Flattens a result for comparison with `brute`.
fn flat(r: Result<LeastExcess, SolveErr>) -> Result<(Vec<BarId>, i64), SolveErr> {
    r.map(|le| (le.bars.to_vec(), le.excess.e4()))
}

/// Checks the result invariants of requirement 3.
fn check_ok(le: &LeastExcess, qty: i64, bars: &[SolveBar]) {
    assert!(le.excess.e4() >= 0, "excess is never negative");
    let mut seen = Vec::new();
    for id in &le.bars {
        assert!(bars.iter().any(|b| b.id == *id), "id comes from the input");
        assert!(!seen.contains(id), "each id at most once");
        seen.push(*id);
    }
    if qty > 0 {
        let sum: i128 = le
            .bars
            .iter()
            .filter_map(|id| bars.iter().find(|b| b.id == *id))
            .map(|b| i128::from(b.weight.e4()))
            .sum();
        assert_eq!(sum - i128::from(qty), i128::from(le.excess.e4()));
    }
}

fn trade(id: i64, qty: i64) -> SolveTrade {
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(7),
        IstDate::from_utc(UtcTime::from_unix_micros(0)),
        i32::try_from(id).unwrap(),
        Qty::from_e4(qty),
        PriceState::OpenPriced,
    )
}

#[test]
fn least_excess_at_fr_83_a() {
    // GC-04a (07-test-plan line 152): 004645 = 30.0422, 004647 = 30.0351; two trades of 30.0000
    // in FIFO order. The newer-listed bar is first in the input so position does not decide it.
    let gc04a = vec![
        SolveBar::new(BarId::new(4645), Qty::from_e4(300_422)),
        SolveBar::new(BarId::new(4647), Qty::from_e4(300_351)),
    ];
    let older = run(300_000, &gc04a).unwrap();
    assert_eq!(older.bars.as_slice(), &[BarId::new(4647)]);
    assert_eq!(older.excess, Qty::from_e4(351));

    let left: Vec<SolveBar> = gc04a
        .iter()
        .copied()
        .filter(|b| !older.bars.contains(&b.id))
        .collect();
    let newer = run(300_000, &left).unwrap();
    assert_eq!(newer.bars.as_slice(), &[BarId::new(4645)]);
    assert_eq!(newer.excess, Qty::from_e4(422));

    // Multi-bar cases where the greedy (largest first) choice is not optimal.
    let decoy = bars_of(&[60, 50, 50]);
    let r = run(100, &decoy).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(2), BarId::new(3)]);
    assert_eq!(r.excess, Qty::from_e4(0));
    assert_eq!(flat(Ok(r)), brute(100, &decoy));

    let decoy = bars_of(&[65, 40, 35, 30]);
    let r = run(70, &decoy).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(2), BarId::new(4)]);
    assert_eq!(r.excess, Qty::from_e4(0));
    assert_eq!(flat(Ok(r)), brute(70, &decoy));

    let decoy = bars_of(&[300_900, 150_200, 150_150, 149_990, 99_000, 51_100]);
    let r = run(300_000, &decoy).unwrap();
    assert_eq!(
        r.bars.as_slice(),
        &[BarId::new(4), BarId::new(5), BarId::new(6)]
    );
    assert_eq!(r.excess, Qty::from_e4(90));
    assert_eq!(flat(Ok(r)), brute(300_000, &decoy));

    // Ties: fewer bars first, then earlier input positions.
    let ties = bars_of(&[50, 100, 50, 100]);
    let r = run(100, &ties).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(2)]);
    assert_eq!(flat(Ok(r)), brute(100, &ties));
}

#[test]
fn least_excess_implements_port_against_mock() {
    let as_fn: LeastExcessFn = least_excess;

    let mut engine = MockAllocEngine::new();
    engine.expect_solve().times(1).returning(move |input| {
        let mut free = input.bars.clone();
        let mut plan = Plan::default();
        for t in &input.trades {
            let cancel = AtomicBool::new(false);
            let bump = Bump::new();
            let chosen = as_fn(t.qty, &free, &cancel, &bump)?;
            plan.lines
                .extend(chosen.bars.iter().map(|&id| PlanLine::new(id, t.id, false)));
            free.retain(|b| !chosen.bars.contains(&b.id));
        }
        Ok(plan)
    });

    let mut input = SolveInput::default();
    input.trades = vec![trade(1, 300_000), trade(2, 300_000)];
    input.bars = vec![
        SolveBar::new(BarId::new(4645), Qty::from_e4(300_422)),
        SolveBar::new(BarId::new(4647), Qty::from_e4(300_351)),
    ];
    let plan = AllocEngine::solve(&engine, &input).unwrap();
    assert_eq!(
        plan.lines,
        vec![
            PlanLine::new(BarId::new(4647), TradeId::new(1), false),
            PlanLine::new(BarId::new(4645), TradeId::new(2), false),
        ]
    );
}

#[test]
fn least_excess_errors_typed_zero_writes() {
    // 129 bars: TooMany(129) before any search.
    let many = bars_of(&[1; 129]);
    let copy = many.clone();
    assert_eq!(run(1, &many), Err(SolveErr::TooMany(129)));
    assert_eq!(many, copy);

    // Exactly 128 bars is allowed.
    let at_limit = bars_of(&[1; 128]);
    let copy = at_limit.clone();
    let r = run(1, &at_limit).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(1)]);
    assert_eq!(at_limit, copy);

    // Too light, and empty with a positive qty.
    let light = bars_of(&[100, 200, 0, -5]);
    let copy = light.clone();
    assert_eq!(run(301, &light), Err(SolveErr::Infeasible));
    assert_eq!(light, copy);
    assert_eq!(run(1, &[]), Err(SolveErr::Infeasible));

    // qty <= 0: empty Ok.
    let some = bars_of(&[10, 20]);
    for q in [0, -1, i64::MIN] {
        let r = run(q, &some).unwrap();
        assert!(r.bars.is_empty());
        assert_eq!(r.excess, Qty::from_e4(0));
    }

    // Zero and negative weights are never chosen.
    let mixed = bars_of(&[0, -10, 40, 0, -1, 60]);
    let r = run(50, &mixed).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(6)]);
    assert_eq!(r.excess, Qty::from_e4(10));
    let r = run(100, &mixed).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(3), BarId::new(6)]);

    // 100 equal bars and an exact multiple: zero excess, found at once.
    let equal = bars_of(&[300_000; 100]);
    let r = run(300_000 * 37, &equal).unwrap();
    assert_eq!(r.bars.len(), 37);
    assert_eq!(r.bars.first(), Some(&BarId::new(1)));
    assert_eq!(r.excess, Qty::from_e4(0));
}

/// Weights for small inputs: the whole i64 range plus small values that make real choices.
fn small_weight() -> impl Strategy<Value = i64> {
    prop_oneof![
        any::<i64>(),
        Just(0i64),
        Just(i64::MIN),
        Just(i64::MAX),
        -10i64..400_000,
    ]
}

/// Weights for large inputs: the whole i64 range and its edges.
fn wide_weight() -> impl Strategy<Value = i64> {
    prop_oneof![
        any::<i64>(),
        Just(0i64),
        Just(-1i64),
        Just(i64::MIN),
        Just(i64::MAX),
    ]
}

fn any_qty() -> impl Strategy<Value = i64> {
    prop_oneof![
        any::<i64>(),
        Just(0i64),
        Just(i64::MIN),
        Just(i64::MAX),
        -10i64..2_000_000,
    ]
}

proptest! {
    #[test]
    fn least_excess_proptest_no_panic(
        weights in prop_oneof![vec(small_weight(), 0..=16), vec(wide_weight(), 17..=140)],
        qty in any_qty(),
    ) {
        let bars = bars_of(&weights);
        let copy = bars.clone();
        let first = run(qty, &bars);
        prop_assert_eq!(&bars, &copy);
        if bars.len() > 128 {
            prop_assert_eq!(first.clone(), Err(SolveErr::TooMany(u32::try_from(bars.len()).unwrap())));
        }
        if bars.len() <= 16 {
            prop_assert_eq!(flat(first.clone()), brute(qty, &bars));
        }
        if let Ok(le) = &first {
            check_ok(le, qty, &bars);
        }
        prop_assert_eq!(first, run(qty, &bars));
    }
}

/// Weights for the oracle cases: small values that make many ties, and coprime values near
/// D3 bar weights that make few.
fn oracle_weight() -> impl Strategy<Value = i64> {
    prop_oneof![
        -3i64..=40,
        prop::sample::select(vec![7i64, 11, 13, 17, 19, 23, 29, 31, 37, 41]),
        300_001i64..=330_000,
        Just(0i64),
    ]
}

proptest! {
    #[test]
    fn least_excess_oracle_both_paths(
        weights in vec(oracle_weight(), 0..=20),
        qty in prop_oneof![-5i64..=200, 0i64..=3_400_000],
    ) {
        let bars = bars_of(&weights);
        let want = oracle(qty, &bars);
        for rebuild in [Rebuild::LastItem, Rebuild::Halves, Rebuild::Auto] {
            let got = forced(qty, &bars, rebuild);
            if let Ok(le) = &got {
                prop_assert!(!le.needs_review, "{:?} tripped the cap", rebuild);
                check_ok(le, qty, &bars);
            }
            prop_assert_eq!(flat(got), want.clone(), "{:?}", rebuild);
        }
    }
}

#[test]
fn least_excess_gcd1_worst_case_both_paths() {
    let (qty, bars) = gcd1_worst();
    assert_eq!(bars.len(), 128);
    assert_eq!(gcd_of(qty, &bars), 1, "worst case has GCD 1");
    let total: i64 = bars.iter().map(|b| b.weight.e4()).sum();
    assert!(total >= qty, "the 128 bars cover 4,200 kg");

    let halves = forced(qty, &bars, Rebuild::Halves).unwrap();
    let last_item = forced(qty, &bars, Rebuild::LastItem).unwrap();
    assert!(!halves.needs_review, "worst case never trips the cap");
    assert_eq!(
        halves, last_item,
        "both reconstruction paths give the same answer"
    );
    assert_eq!(
        run(qty, &bars).unwrap(),
        halves,
        "Auto takes the Halves path"
    );
    check_ok(&halves, qty, &bars);
}

#[test]
fn least_excess_same_input_same_output() {
    let (qty, bars) = gcd1_worst();
    let small = bars_of(&[300_422, 300_351, 150_200, 150_150, 149_990, 99_000, 51_100]);
    for (q, b) in [(qty / 4, &bars), (300_000, &small)] {
        let bump = Bump::new();
        let clear = least_excess(Qty::from_e4(q), b, &AtomicBool::new(false), &bump).unwrap();
        let set = least_excess(Qty::from_e4(q), b, &AtomicBool::new(true), &bump).unwrap();
        assert_eq!(clear, set, "the cancel flag is never read");
        for _ in 0..3 {
            assert_eq!(run(q, b).unwrap(), clear, "repeated runs agree");
        }
        assert!(!clear.needs_review);
    }
}

#[test]
fn least_excess_work_cap_trip_needs_review() {
    // DP path: every cap from 0 up gives a valid cover; small caps flag it, the full cap does
    // not, and no cap gives an error.
    let bars = bars_of(&[65, 40, 35, 30, 61, 47, 52, 33, 29, 44]);
    let mut flagged = 0;
    for rebuild in [Rebuild::LastItem, Rebuild::Halves] {
        for cap in 0..400 {
            let le = least_excess_with(Qty::from_e4(170), &bars, cap, rebuild).unwrap();
            check_ok(&le, 170, &bars);
            assert!(!le.bars.is_empty());
            flagged += usize::from(le.needs_review);
        }
        let le = least_excess_with(Qty::from_e4(170), &bars, WORK_CAP, rebuild).unwrap();
        assert!(!le.needs_review);
        assert_eq!(flat(Ok(le)), brute(170, &bars));
    }
    assert!(flagged > 0, "small caps trip");

    // Fallback path (weights near i64::MAX do not fit the DP): a tiny cap still covers.
    let wide = bars_of(&[i64::MAX - 7, i64::MAX / 3, i64::MAX / 5, i64::MAX / 7, 3]);
    for cap in 0..20 {
        let le = least_excess_with(Qty::from_e4(i64::MAX / 2), &wide, cap, Rebuild::Auto).unwrap();
        check_ok(&le, i64::MAX / 2, &wide);
    }
    let le = least_excess_with(Qty::from_e4(i64::MAX / 2), &wide, 0, Rebuild::Auto).unwrap();
    assert!(le.needs_review);
    assert_eq!(
        le.bars.as_slice(),
        &[BarId::new(1)],
        "input-order prefix cover"
    );

    // TooMany and Infeasible are still errors at any cap.
    assert_eq!(
        least_excess_with(Qty::from_e4(1), &bars_of(&[1; 129]), 0, Rebuild::Auto),
        Err(SolveErr::TooMany(129))
    );
    assert_eq!(
        least_excess_with(Qty::from_e4(500), &bars, 0, Rebuild::Auto),
        Err(SolveErr::Infeasible)
    );
}

/// Marker for the 100% line-coverage requirement on `src/least_excess/`: runs every path once
/// (CR-048: LastItem, Halves, fallback, cap trip and GCD scaling). The figure itself comes from
/// `cargo llvm-cov` and is recorded in `evidence/CR-048/`.
#[test]
fn least_excess_hot_path_100pct_lines() {
    assert_eq!(run(1, &bars_of(&[1; 129])), Err(SolveErr::TooMany(129)));
    assert_eq!(run(5, &bars_of(&[1, 2])), Err(SolveErr::Infeasible));
    assert!(run(0, &bars_of(&[1])).unwrap().bars.is_empty());
    let r = run(7, &bars_of(&[5, 0, 4, 3, -2, 2])).unwrap();
    assert_eq!(r.excess, Qty::from_e4(0));
    assert_eq!(r.bars.as_slice(), &[BarId::new(1), BarId::new(6)]);
    let r = run(8, &bars_of(&[5, 4, 6])).unwrap();
    assert_eq!(r.excess, Qty::from_e4(1));

    // GCD scaling: every weight and the target are multiples of 5,000.
    let scaled = bars_of(&[65_000, 40_000, 35_000, 30_000]);
    assert_eq!(gcd_of(70_000, &scaled), 5_000);
    let r = run(70_000, &scaled).unwrap();
    assert_eq!(r.bars.as_slice(), &[BarId::new(2), BarId::new(4)]);

    // LastItem and Halves forced on the same input, both equal to the oracle.
    let bars = bars_of(&[300_900, 150_200, 150_150, 149_990, 99_000, 51_100, 70, 130]);
    for rebuild in [Rebuild::LastItem, Rebuild::Halves] {
        assert_eq!(
            flat(forced(300_000, &bars, rebuild)),
            oracle(300_000, &bars)
        );
    }

    // Auto picks Halves when the u8 array would not fit: 1,600 kg, GCD 1.
    let heavy: Vec<i64> = (0..60).map(|i| 310_001 + 977 * i).collect();
    let heavy = bars_of(&heavy);
    assert_eq!(gcd_of(16_000_000, &heavy), 1);
    let auto = run(16_000_000, &heavy).unwrap();
    assert_eq!(auto, forced(16_000_000, &heavy, Rebuild::Halves).unwrap());
    assert!(!auto.needs_review);

    // Fallback: weights near i64::MAX finish exactly, unflagged.
    let wide = bars_of(&[i64::MAX, i64::MAX / 2, i64::MAX / 2 + 1, 5]);
    let r = run(i64::MAX - 1, &wide).unwrap();
    assert!(!r.needs_review);
    assert_eq!(flat(Ok(r)), brute(i64::MAX - 1, &wide));

    // Cap trip on both paths.
    assert!(
        least_excess_with(
            Qty::from_e4(170),
            &bars_of(&[65, 40, 35, 30]),
            3,
            Rebuild::Auto
        )
        .unwrap()
        .needs_review
    );
    assert!(
        least_excess_with(Qty::from_e4(i64::MAX - 1), &wide, 1, Rebuild::Auto)
            .unwrap()
            .needs_review
    );
    // The scratch this thread grew stays inside the 16 MiB budget.
    assert!(thread_scratch_bytes() <= 16 * 1024 * 1024);
}
