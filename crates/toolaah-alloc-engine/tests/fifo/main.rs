// U1.20 visible tests for M11 FIFO order (FR-18, FR-82; 03-hld-modules §2 M11).
// Every test name contains `fifo`, so
// `cargo nextest run -p toolaah-alloc-engine -E 'test(/fifo/)'` selects them.
// Fixtures are inline because GC-04a is not on `main`.

use bumpalo::Bump;
use proptest::prelude::*;
use toolaah_alloc_engine::fifo::fifo_order;
use toolaah_ports::{
    AllocEngine, IstDate, MockAllocEngine, Plan, PlanLine, PriceState, Side, SolveInput, SolveTrade,
};
use toolaah_types::{BarId, LegalEntityId, Qty, TradeId};

fn day(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

fn trade(id: i64, side: Side, d: IstDate, serial: i32, price_state: PriceState) -> SolveTrade {
    SolveTrade::new(
        TradeId::new(id),
        side,
        LegalEntityId::new(1),
        d,
        serial,
        Qty::from_e4(10_000),
        price_state,
    )
}

fn ids(trades: &[SolveTrade]) -> Vec<i64> {
    trades.iter().map(|t| t.id.get()).collect()
}

/// Shuffled priced trades over five days, with a month and a year boundary.
/// The day order differs from both the serial order and the input order.
fn priced_fixture(side: Side) -> Vec<SolveTrade> {
    let p = PriceState::OpenPriced;
    vec![
        trade(1, side, day(2027, 1, 1), 1, p),
        trade(2, side, day(2026, 12, 31), 9, p),
        trade(3, side, day(2026, 11, 30), 7, p),
        trade(4, side, day(2026, 12, 31), 4, p),
        trade(5, side, day(2026, 12, 1), 2, p),
        trade(6, side, day(2027, 1, 1), 0, p),
        trade(7, side, day(2026, 11, 30), 8, p),
    ]
}

/// Expected (day, serial) order of `priced_fixture`.
const PRICED_ORDER: [i64; 7] = [3, 7, 5, 4, 2, 6, 1];

#[test]
fn fifo_at_fr_18_a() {
    let bump = Bump::new();
    let buys = fifo_order(&priced_fixture(Side::Buy), &bump);
    let sells = fifo_order(&priced_fixture(Side::Sell), &bump);
    assert_eq!(ids(buys), PRICED_ORDER);
    assert_eq!(ids(sells), PRICED_ORDER);
    assert!(buys.iter().all(|t| t.side == Side::Buy));
    assert!(sells.iter().all(|t| t.side == Side::Sell));

    // Mixed sides follow the same key; side is not part of it.
    let mut mixed = priced_fixture(Side::Buy);
    for t in mixed.iter_mut().step_by(2) {
        t.side = Side::Sell;
    }
    assert_eq!(ids(fifo_order(&mixed, &bump)), PRICED_ORDER);
}

#[test]
fn fifo_at_fr_82_a() {
    let bump = Bump::new();
    let u = PriceState::OpenUnpriced;
    let mut input = priced_fixture(Side::Buy);
    // Earliest day and lowest serial of all.
    input.insert(0, trade(100, Side::Buy, day(2026, 1, 1), i32::MIN, u));
    // Same day and serial as priced trade 4.
    input.insert(3, trade(101, Side::Sell, day(2026, 12, 31), 4, u));
    input.push(trade(102, Side::Sell, day(2027, 6, 1), 3, u));

    let out = fifo_order(&input, &bump);
    assert_eq!(ids(out), PRICED_ORDER);
    assert!(out.iter().all(|t| t.price_state == PriceState::OpenPriced));
    for unpriced in [100, 101, 102] {
        assert!(
            !ids(out).contains(&unpriced),
            "unpriced {unpriced} got a slot"
        );
    }
}

#[test]
fn fifo_implements_port_against_mock() {
    let as_fn: for<'b> fn(&[SolveTrade], &'b Bump) -> &'b [SolveTrade] = fifo_order;

    let mut engine = MockAllocEngine::new();
    engine.expect_solve().times(1).returning(move |input| {
        let mut plan = Plan::default();
        let bump = Bump::new();
        plan.lines = as_fn(&input.trades, &bump)
            .iter()
            .enumerate()
            .map(|(n, t)| PlanLine::new(BarId::new(n as i64), t.id, false))
            .collect();
        Ok(plan)
    });

    let mut input = SolveInput::default();
    input.trades = priced_fixture(Side::Sell);
    input.trades.push(trade(
        200,
        Side::Buy,
        day(2026, 1, 1),
        0,
        PriceState::OpenUnpriced,
    ));

    let plan = AllocEngine::solve(&engine, &input).expect("mock returns a plan");
    let plan_ids: Vec<i64> = plan.lines.iter().map(|l| l.trade_id.get()).collect();
    assert_eq!(plan_ids, PRICED_ORDER);
}

#[test]
fn fifo_errors_typed_zero_writes() {
    let bump = Bump::new();
    assert!(fifo_order(&[], &bump).is_empty());

    let u = PriceState::OpenUnpriced;
    let unpriced = [
        trade(1, Side::Buy, day(2026, 5, 1), 1, u),
        trade(2, Side::Sell, day(2026, 4, 1), 2, u),
    ];
    assert!(fifo_order(&unpriced, &bump).is_empty());

    let mut mixed = priced_fixture(Side::Buy);
    mixed.push(trade(9, Side::Sell, day(2026, 1, 1), 0, u));
    let before = mixed.clone();
    let _ = fifo_order(&mixed, &bump);
    assert_eq!(mixed, before);

    // Same day and serial keep their input order (stable sort).
    let p = PriceState::OpenPriced;
    let ties = [
        trade(30, Side::Sell, day(2026, 3, 3), 5, p),
        trade(10, Side::Buy, day(2026, 3, 3), 5, p),
        trade(20, Side::Sell, day(2026, 3, 3), 5, p),
        trade(5, Side::Buy, day(2026, 3, 2), 5, p),
    ];
    assert_eq!(ids(fifo_order(&ties, &bump)), [5, 30, 10, 20]);
}

#[test]
fn fifo_hot_path_100pct_lines() {
    let bump = Bump::new();
    // Runs every path of src/fifo/: empty, filtered out, kept and sorted.
    // The coverage figure for src/fifo/ is recorded in evidence/U1.20/.
    assert!(fifo_order(&[], &bump).is_empty());
    let input = [
        trade(2, Side::Buy, day(2026, 2, 2), 1, PriceState::OpenPriced),
        trade(3, Side::Buy, day(2026, 1, 1), 1, PriceState::OpenUnpriced),
        trade(1, Side::Sell, day(2026, 1, 1), 1, PriceState::OpenPriced),
    ];
    assert_eq!(ids(fifo_order(&input, &bump)), [1, 2]);
}

fn any_trade() -> impl Strategy<Value = SolveTrade> {
    (
        any::<i64>(),
        any::<bool>(),
        any::<i32>(),
        any::<u8>(),
        any::<u8>(),
        prop_oneof![Just(i32::MIN), Just(i32::MAX), any::<i32>()],
        any::<i64>(),
        any::<bool>(),
    )
        .prop_map(|(id, buy, year, month, d, serial, qty, priced)| {
            SolveTrade::new(
                TradeId::new(id),
                if buy { Side::Buy } else { Side::Sell },
                LegalEntityId::new(1),
                day(year, month, d),
                serial,
                Qty::from_e4(qty),
                if priced {
                    PriceState::OpenPriced
                } else {
                    PriceState::OpenUnpriced
                },
            )
        })
}

proptest! {
    #[test]
    fn fifo_proptest_no_panic(input in prop::collection::vec(any_trade(), 0..=300)) {
        let bump = Bump::new();
        let out = fifo_order(&input, &bump);

        let mut want: Vec<i64> = input
            .iter()
            .filter(|t| t.price_state == PriceState::OpenPriced)
            .map(|t| t.id.get())
            .collect();
        let mut got = ids(out);
        want.sort_unstable();
        got.sort_unstable();
        prop_assert_eq!(got, want);
        prop_assert!(out.iter().all(|t| input.contains(t)));
        prop_assert!(
            out.windows(2)
                .all(|w| w.first().map(|a| (a.trade_day, a.serial))
                    <= w.last().map(|b| (b.trade_day, b.serial)))
        );
        prop_assert_eq!(fifo_order(&input, &bump), out);
    }
}
