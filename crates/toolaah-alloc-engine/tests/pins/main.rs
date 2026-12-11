//! U1.22 tests: pinned bars kept, the rest handed to the solver (FR-84; 03-hld-modules §2 M11).

use bumpalo::Bump;
use proptest::prelude::*;
use toolaah_alloc_engine::pins::{PinSplit, split_pins};
use toolaah_ports::{
    AllocEngine, IstDate, MockAllocEngine, Plan, PlanLine, PriceState, Side, SolveBar, SolveErr,
    SolveInput, SolveTrade,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

const DAY: IstDate = IstDate {
    year: 2026,
    month: 11,
    day: 28,
};

fn trade(id: i64, qty: i64, priced: bool) -> SolveTrade {
    let state = if priced {
        PriceState::OpenPriced
    } else {
        PriceState::OpenUnpriced
    };
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(7),
        DAY,
        i32::try_from(id).unwrap_or(0),
        Qty::from_e4(qty),
        state,
    )
}

fn bar(id: i64, weight: i64) -> SolveBar {
    SolveBar::new(BarId::new(id), Qty::from_e4(weight))
}

fn pin(bar_id: i64, trade_id: i64) -> PlanLine {
    PlanLine::new(BarId::new(bar_id), TradeId::new(trade_id), true)
}

fn input(trades: Vec<SolveTrade>, bars: Vec<SolveBar>, pins: Vec<PlanLine>) -> SolveInput {
    let mut i = SolveInput::default();
    i.trades = trades;
    i.bars = bars;
    i.pins = pins;
    i
}

fn with_qty(t: SolveTrade, qty: i64) -> SolveTrade {
    let mut t = t;
    t.qty = Qty::from_e4(qty);
    t
}

/// Mirror of the spec's validity rule (requirement 4), used by the property test.
fn pin_is_valid(input: &SolveInput, p: &PlanLine) -> bool {
    let trades: Vec<&SolveTrade> = input.trades.iter().filter(|t| t.id == p.trade_id).collect();
    let bars: Vec<&SolveBar> = input.bars.iter().filter(|b| b.id == p.bar_id).collect();
    let conflict = input
        .pins
        .iter()
        .any(|o| o.bar_id == p.bar_id && o.trade_id != p.trade_id);
    trades.len() == 1
        && matches!(trades[0].price_state, PriceState::OpenPriced)
        && bars.len() == 1
        && bars[0].weight.e4() > 0
        && !conflict
}

#[test]
fn pins_at_fr_84_a() {
    let bump = Bump::new();
    let trades = vec![
        trade(1, 100_000, true),
        trade(2, 50_000, true),
        trade(3, 80_000, true),
    ];
    let bars = vec![
        bar(10, 30_000),
        bar(11, 60_000),
        bar(12, 20_000),
        bar(13, 40_000),
        bar(14, 10_000),
        bar(15, 25_000),
    ];
    let first_in = input(trades.clone(), bars.clone(), vec![pin(11, 1), pin(13, 2)]);
    let first = split_pins(&first_in, &bump).expect("first run");

    assert_eq!(first.kept, vec![pin(11, 1), pin(13, 2)]);
    assert!(first.kept.iter().all(|l| l.pinned));
    assert_eq!(
        first.free_bars,
        vec![
            bar(10, 30_000),
            bar(12, 20_000),
            bar(14, 10_000),
            bar(15, 25_000)
        ]
    );
    assert_eq!(
        first.open_trades,
        vec![
            with_qty(trades[0], 40_000),
            with_qty(trades[1], 10_000),
            trades[2]
        ]
    );

    // A trade fully covered by its pin leaves open_trades.
    let covered = split_pins(
        &input(trades.clone(), bars.clone(), vec![pin(11, 2)]),
        &bump,
    )
    .expect("covered");
    assert_eq!(covered.kept, vec![pin(11, 2)]);
    assert_eq!(covered.open_trades, vec![trades[0], trades[2]]);

    // Re-run with the kept pins: the pins stay and the split is identical.
    let second = split_pins(&input(trades, bars, first.kept.to_vec()), &bump).expect("re-run");
    assert_eq!(second.kept, first.kept);
    assert_eq!(second, first);
}

#[test]
fn pins_invalid_dropped() {
    let bump = Bump::new();
    let trades = vec![
        trade(1, 100_000, true),
        trade(2, 100_000, false),
        trade(3, 100_000, true),
        trade(3, 70_000, true),
        trade(4, 100_000, true),
        trade(5, 100_000, true),
    ];
    let bars = vec![
        bar(10, 30_000),
        bar(11, 30_000),
        bar(12, 30_000),
        bar(13, 0),
        bar(14, 30_000),
        bar(15, 20_000),
    ];
    let cases: Vec<(&str, Vec<PlanLine>)> = vec![
        ("unknown trade", vec![pin(10, 99)]),
        ("unpriced trade", vec![pin(10, 2)]),
        ("trade id twice", vec![pin(11, 3)]),
        ("unknown bar", vec![pin(99, 1)]),
        ("zero weight bar", vec![pin(13, 1)]),
        ("bar on two trades", vec![pin(14, 4), pin(14, 5)]),
    ];
    for (name, pins) in cases {
        let i = input(trades.clone(), bars.clone(), pins);
        let s = split_pins(&i, &bump).expect(name);
        assert!(s.kept.is_empty(), "{name}: kept {:?}", s.kept);
        // Every bar, including the pinned one, stays free.
        assert_eq!(s.free_bars, bars, "{name}: free bars changed");
        assert_eq!(s.open_trades, trades, "{name}: trade qty changed");
    }

    // An identical duplicate pin is kept once.
    let i = input(trades.clone(), bars.clone(), vec![pin(15, 1), pin(15, 1)]);
    let s = split_pins(&i, &bump).expect("duplicate");
    assert_eq!(s.kept, vec![pin(15, 1)]);
    assert!(!s.free_bars.iter().any(|b| b.id == BarId::new(15)));
    assert_eq!(s.open_trades.first(), Some(&with_qty(trades[0], 80_000)));

    // The input `pinned` flag does not matter.
    let unflagged = PlanLine::new(BarId::new(15), TradeId::new(1), false);
    let s = split_pins(&input(trades.clone(), bars.clone(), vec![unflagged]), &bump)
        .expect("unflagged");
    assert_eq!(s.kept, vec![pin(15, 1)]);
}

#[test]
fn pins_bar_must_be_in_bars() {
    let bump = Bump::new();
    let trades = vec![trade(1, 100_000, true)];
    let pins = vec![pin(20, 1)];

    // (a) The pinned bar is missing from `bars`: the pin is dropped, the qty is unchanged.
    let missing = input(trades.clone(), vec![bar(21, 30_000)], pins.clone());
    let s = split_pins(&missing, &bump).expect("bar missing");
    assert!(s.kept.is_empty(), "kept {:?}", s.kept);
    assert_eq!(s.open_trades, vec![trades[0]]);

    // (b) The pinned bar is in `bars` once with weight > 0: the pin is kept, the bar is not
    // free and the trade's qty drops by the bar's weight.
    let present = input(
        trades.clone(),
        vec![bar(20, 30_000), bar(21, 30_000)],
        pins.clone(),
    );
    let s = split_pins(&present, &bump).expect("bar present");
    assert_eq!(s.kept, pins);
    assert!(!s.free_bars.iter().any(|b| b.id == BarId::new(20)));
    assert_eq!(s.open_trades, vec![with_qty(trades[0], 70_000)]);
}

#[test]
fn pins_implements_port_against_mock() {
    let bump = Bump::new();
    let as_fn: for<'b> fn(&SolveInput, &'b Bump) -> Result<PinSplit<'b>, SolveErr> = split_pins;

    let mut mock = MockAllocEngine::new();
    mock.expect_solve().times(1).returning(move |i| {
        let mut plan = Plan::default();
        let bump = Bump::new();
        plan.lines = as_fn(i, &bump)?.kept.to_vec();
        Ok(plan)
    });

    let i = input(
        vec![trade(1, 100_000, true), trade(2, 100_000, true)],
        vec![bar(10, 30_000), bar(11, 30_000)],
        vec![pin(11, 2)],
    );
    let engine: &dyn AllocEngine = &mock;
    let plan = engine.solve(&i).expect("mock solve");
    assert_eq!(plan.lines, vec![pin(11, 2)]);
    assert_eq!(plan.lines, split_pins(&i, &bump).expect("direct").kept);
}

#[test]
fn pins_errors_typed_zero_writes() {
    let bump = Bump::new();
    let many_bars = input(
        vec![trade(1, 100_000, true)],
        (0..129).map(|n| bar(n, 10_000)).collect(),
        vec![pin(0, 1)],
    );
    let before = many_bars.clone();
    assert_eq!(split_pins(&many_bars, &bump), Err(SolveErr::TooMany(129)));
    assert_eq!(many_bars, before);

    let many_pins = input(
        vec![trade(1, 100_000, true)],
        (0..128).map(|n| bar(n, 10_000)).collect(),
        (0..129).map(|n| pin(n % 128, 1)).collect(),
    );
    let before = many_pins.clone();
    assert_eq!(split_pins(&many_pins, &bump), Err(SolveErr::TooMany(129)));
    assert_eq!(many_pins, before);

    let overflow = input(
        vec![trade(1, 100_000, true)],
        vec![bar(10, i64::MAX), bar(11, i64::MAX)],
        vec![pin(10, 1), pin(11, 1)],
    );
    let before = overflow.clone();
    assert_eq!(split_pins(&overflow, &bump), Err(SolveErr::Infeasible));
    assert_eq!(overflow, before);

    let empty = split_pins(&SolveInput::default(), &bump).expect("empty");
    assert!(empty.kept.is_empty());
    assert!(empty.free_bars.is_empty());
    assert!(empty.open_trades.is_empty());

    // Exactly 128 bars and 128 pins is within the limit.
    let at_limit = input(
        vec![trade(1, 100_000, true)],
        (0..128).map(|n| bar(n, 10_000)).collect(),
        (0..128).map(|n| pin(n, 1)).collect(),
    );
    assert!(split_pins(&at_limit, &bump).is_ok());
}

#[test]
fn pins_hot_path_100pct_lines() {
    let bump = Bump::new();
    // Marker: walks every branch of src/pins; the coverage figure is in evidence/U1.22.
    let i = input(
        vec![
            trade(1, 100_000, true),
            trade(2, 10_000, true),
            trade(3, 50_000, false),
            trade(4, i64::MIN, true),
        ],
        vec![
            bar(10, 30_000),
            bar(11, 30_000),
            bar(12, 0),
            bar(13, 5_000),
            bar(14, 1),
        ],
        vec![
            pin(10, 1),
            pin(10, 1),
            pin(11, 2),
            pin(12, 1),
            pin(13, 3),
            pin(99, 1),
            pin(14, 4),
        ],
    );
    let s = split_pins(&i, &bump);
    // Trade 4: i64::MIN - 1 overflows.
    assert_eq!(s, Err(SolveErr::Infeasible));

    let mut ok = i.clone();
    ok.pins.pop();
    let s = split_pins(&ok, &bump).expect("ok");
    assert_eq!(s.kept, vec![pin(10, 1), pin(11, 2)]);
    assert_eq!(
        s.open_trades,
        vec![with_qty(ok.trades[0], 70_000), ok.trades[2], ok.trades[3]]
    );
}

fn arb_input() -> impl Strategy<Value = SolveInput> {
    let w = prop_oneof![
        Just(i64::MIN),
        Just(0i64),
        Just(i64::MAX),
        -5i64..200_000,
        any::<i64>()
    ];
    let q = w.clone();
    let trades = proptest::collection::vec((0i64..8, q, any::<bool>()), 0..=60).prop_map(|v| {
        v.into_iter()
            .map(|(id, qty, p)| trade(id, qty, p))
            .collect()
    });
    let bars = proptest::collection::vec((0i64..160, w), 0..=140)
        .prop_map(|v| v.into_iter().map(|(id, wt)| bar(id, wt)).collect());
    let pins =
        proptest::collection::vec((0i64..160, 0i64..10, any::<bool>()), 0..=140).prop_map(|v| {
            v.into_iter()
                .map(|(b, t, f)| PlanLine::new(BarId::new(b), TradeId::new(t), f))
                .collect()
        });
    (trades, bars, pins).prop_map(|(t, b, p)| input(t, b, p))
}

proptest! {
    #[test]
    fn pins_proptest_no_panic(i in arb_input()) {
        let bump = Bump::new();
        let before = i.clone();
        let first = split_pins(&i, &bump);
        prop_assert_eq!(&i, &before);
        prop_assert_eq!(&first, &split_pins(&i, &bump));
        if let Ok(s) = first {
            for (n, k) in s.kept.iter().enumerate() {
                prop_assert!(k.pinned);
                prop_assert!(pin_is_valid(&i, k), "invalid kept pin {:?}", k);
                prop_assert!(!s.kept.iter().skip(n + 1).any(|o| o.bar_id == k.bar_id));
                prop_assert!(!s.free_bars.iter().any(|b| b.id == k.bar_id));
            }
            let mut all: Vec<BarId> = s.free_bars.iter().map(|b| b.id).collect();
            all.extend(s.kept.iter().map(|k| k.bar_id));
            all.sort_by_key(|b| b.get());
            let mut want: Vec<BarId> = i.bars.iter().map(|b| b.id).collect();
            want.sort_by_key(|b| b.get());
            want.dedup();
            all.dedup();
            prop_assert_eq!(all, want);

            let mut again = i.clone();
            again.pins = s.kept.to_vec();
            let rerun = split_pins(&again, &bump);
            prop_assert_eq!(rerun.map(|r| r.kept), Ok(s.kept));
        }
    }
}
