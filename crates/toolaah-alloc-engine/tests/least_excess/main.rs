//! U1.21 tests for `least_excess` (FR-83, AT-FR-83-a / GC-04a; 04-lld/01-budgets-pure M11).
//! Every test name contains `least_excess`, so `-E 'test(/least_excess/)'` selects them all.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use bumpalo::Bump;
use proptest::collection::vec;
use proptest::prelude::*;
use toolaah_alloc_engine::least_excess::{LeastExcess, least_excess};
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

    // A flag set before the call wins, even with one bar that fits.
    let one = bars_of(&[300_351]);
    let copy = one.clone();
    let cancel = AtomicBool::new(true);
    let bump = Bump::new();
    assert_eq!(
        least_excess(Qty::from_e4(300_000), &one, &cancel, &bump),
        Err(SolveErr::Deadline)
    );
    assert_eq!(one, copy);

    // A flag set during a long search: 100 distinct even weights and an odd qty near half the
    // total, so no subset has zero excess (no early stop) and about C(100, 50) subsets are live.
    let weights: Vec<i64> = (0..100).map(|i| 300_000 + 2 * i).collect();
    let long = bars_of(&weights);
    let copy = long.clone();
    let total: i64 = weights.iter().sum();
    let qty = (total / 2) | 1;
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
        let result = least_excess(Qty::from_e4(qty), &long, &cancel, &bump);
        done_tx.send(()).unwrap();
        (result, setter.join().unwrap())
    });
    assert_eq!(result, Err(SolveErr::Deadline));
    assert!(in_time, "returned within 5 s of the flag being set");
    assert_eq!(long, copy);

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

/// Marker for the 100% line-coverage requirement on `src/least_excess/`: runs every path once.
/// The figure itself comes from `cargo llvm-cov` and is recorded in `evidence/U1.21/`.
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
}
