//! AT-FR-56-a: 7 @ R1, delivered 6.8 final: closed with 0.2 credited at R1; not final stays pending (FR-17).

use toolaah_delivery::extra_short::Settlement;
use toolaah_ports::Side;
use toolaah_types::{Qty, value_at_rate};

use crate::{BASIS, DAY_RATE, Fake, QTY_7, R1, R2, T1, V1, block_on, ctx, kg, rates, trade};

#[test]
fn extra_short_at_fr_56_a() {
    for side in [Side::Buy, Side::Sell] {
        // Final short delivery: close and credit the short at the trade rate.
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_delivered(T1, Qty::from_e4(68_000));
        assert_eq!(fake.pending(T1), Qty::from_e4(2_000));

        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap();

        let saved = fake.saved();
        assert_eq!(saved.len(), 1, "{side:?}");
        let Some(Settlement::Short(close)) = saved.first() else {
            panic!("expected a short close, got {saved:?}");
        };
        assert_eq!(close.trade_id, T1);
        assert_eq!(close.short_qty, Qty::from_e4(2_000));
        // Credit at the trade rate R1, never at R2 or the delivery-day rate.
        assert_eq!(close.rate, R1);
        assert_ne!(close.rate, R2);
        assert_ne!(close.rate, DAY_RATE);
        assert_eq!(
            close.amount,
            value_at_rate(Qty::from_e4(2_000), R1, BASIS).unwrap()
        );
        assert_eq!(close.expected_version, V1);
        assert_eq!(fake.pending(T1), Qty::from_e4(0));
        let row = &fake.committed().trades[&T1];
        assert_eq!(row.qty.value, QTY_7);
        assert_eq!(row.rate, Some(R1));

        // Not final (FR-17): nothing saved, 0.2 still pending.
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_delivered(T1, Qty::from_e4(68_000));
        let before = fake.committed();

        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), false)).unwrap();

        assert!(fake.saved().is_empty(), "{side:?}");
        assert_eq!(fake.committed(), before);
        assert_eq!(fake.pending(T1), Qty::from_e4(2_000));
    }
}
