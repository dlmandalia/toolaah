//! CR-035: a final short opens the OPEN `carry_settle` ask in its own transaction and leaves the trade
//! open; it never stamps `closed_short_at` and saves no credit (04-lld/10-delta-v053-txn.md §1, §3).

use toolaah_delivery::extra_short::Settlement;
use toolaah_ports::{ErrorCode, Side};
use toolaah_types::Qty;

use crate::{Fake, R2, T1, V1, block_on, ctx, err, kg, rates, trade};

const SHORT: Qty = Qty::from_e4(2_000);

/// (a) 7 kg trade, 6.8 kg delivered final: one committed OPEN ask for 0.2 kg, no stamp, no
/// settlement, the trade not settled and its version unchanged.
#[test]
fn carry_settle_ask_opened_on_final_short() {
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
        assert_eq!(fake.asks(), vec![(T1, SHORT)], "{side:?}");
        assert_eq!(fake.ask_calls(), vec![(T1, SHORT)], "{side:?}");
        assert_eq!(fake.stamp(T1), None, "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
        let row = &fake.committed().trades[&T1];
        assert!(!row.settled, "{side:?}");
        assert_eq!(row.version, V1, "{side:?}");
    }
}

/// (b) The same final short twice: both succeed and there is still one OPEN ask.
#[test]
fn carry_settle_ask_double_tap_keeps_one() {
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        for _ in 0..2 {
            assert_eq!(
                block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
                Ok(()),
                "{side:?}"
            );
        }
        assert_eq!(fake.asks(), vec![(T1, SHORT)], "{side:?}");
        assert_eq!(fake.ask_calls().len(), 2, "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
        assert_eq!(fake.stamp(T1), None, "{side:?}");
    }
}

/// (c) Over-delivery, exact fill and short-not-final never call the hook; the extra still bills.
#[test]
fn carry_settle_ask_not_called_off_final_short() {
    let cases = [
        (72_000, true),
        (72_000, false),
        (70_000, true),
        (70_000, false),
        (68_000, false),
    ];
    for side in [Side::Buy, Side::Sell] {
        for (delivered, is_final) in cases {
            let fake = Fake::with_trade(trade(side), rates(Some(R2)));
            assert_eq!(
                block_on(fake.core().extra_short(&ctx(), T1, kg(delivered), is_final)),
                Ok(()),
                "{side:?} {delivered} {is_final}"
            );
            assert!(
                fake.ask_calls().is_empty(),
                "{side:?} {delivered} {is_final}"
            );
            assert!(fake.asks().is_empty(), "{side:?} {delivered} {is_final}");
            let saved = fake.saved();
            if delivered > 70_000 {
                assert!(
                    matches!(saved.as_slice(), [Settlement::Extra(b)] if b.trade_id == T1),
                    "{side:?} {delivered} {is_final}: {saved:?}"
                );
            } else {
                assert!(saved.is_empty(), "{side:?} {delivered} {is_final}");
            }
        }
    }
}

/// (d) The final-short path never executes the CR-034 stamp, or any statement.
#[test]
fn carry_settle_ask_never_stamps() {
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap();
        assert!(fake.executed().is_empty(), "{side:?}");
        assert_eq!(fake.stamp(T1), None, "{side:?}");
    }
}

/// (e) An ask or commit fault returns the injected error and commits nothing.
#[test]
fn carry_settle_ask_fault_commits_nothing() {
    for side in [Side::Buy, Side::Sell] {
        for name in ["ask", "commit"] {
            let fake = Fake::with_trade(trade(side), rates(Some(R2)));
            fake.faults(|f| {
                let slot = match name {
                    "ask" => &mut f.ask,
                    _ => &mut f.commit,
                };
                *slot = Some(err(ErrorCode::Deadline));
            });
            let before = fake.committed();
            let e = block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap_err();
            assert_eq!(e, err(ErrorCode::Deadline), "{side:?} {name}");
            assert!(fake.asks().is_empty(), "{side:?} {name}");
            assert!(fake.saved().is_empty(), "{side:?} {name}");
            assert_eq!(fake.stamp(T1), None, "{side:?} {name}");
            assert_eq!(fake.committed(), before, "{side:?} {name}");
        }
    }
}

/// (f) An unpriced trade still opens the ask on a final short: no credit is computed.
#[test]
fn carry_settle_ask_opened_on_unpriced_trade() {
    for side in [Side::Buy, Side::Sell] {
        let mut row = trade(side);
        row.rate = None;
        let fake = Fake::with_trade(row, rates(Some(R2)));
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
        assert_eq!(fake.asks(), vec![(T1, SHORT)], "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
    }
}
