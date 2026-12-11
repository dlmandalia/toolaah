//! AT-FR-56-a: 7 @ R1, delivered 6.8 final: the carry/settle ask opens and the trade stays open with
//! 0.2 pending (CR-035); not final stays pending with nothing written (FR-17).

use toolaah_ports::Side;
use toolaah_types::Qty;

use crate::{Fake, QTY_7, R1, R2, T1, V1, block_on, ctx, kg, rates, trade};

#[test]
fn extra_short_at_fr_56_a() {
    for side in [Side::Buy, Side::Sell] {
        // Final short delivery: one OPEN ask for the 0.2 short; no credit, no stamp, trade open.
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_delivered(T1, Qty::from_e4(68_000));
        assert_eq!(fake.pending(T1), Qty::from_e4(2_000));

        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap();

        assert_eq!(fake.asks(), vec![(T1, Qty::from_e4(2_000))], "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
        assert_eq!(fake.stamp(T1), None, "{side:?}");
        assert_eq!(fake.pending(T1), Qty::from_e4(2_000));
        let row = &fake.committed().trades[&T1];
        assert_eq!(row.qty.value, QTY_7);
        assert_eq!(row.rate, Some(R1));
        assert!(!row.settled);
        assert_eq!(row.version, V1);

        // Not final (FR-17): nothing saved, no ask, 0.2 still pending.
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_delivered(T1, Qty::from_e4(68_000));
        let before = fake.committed();

        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), false)).unwrap();

        assert!(fake.saved().is_empty(), "{side:?}");
        assert!(fake.asks().is_empty(), "{side:?}");
        assert_eq!(fake.committed(), before);
        assert_eq!(fake.pending(T1), Qty::from_e4(2_000));
    }
}
