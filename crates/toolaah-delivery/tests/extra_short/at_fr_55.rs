//! AT-FR-55-a: 7 @ R1, delivered 7.2: 0.2 billed at the invoice extra rate R2, or the delivery-day rate when there is none.

use toolaah_delivery::extra_short::{RateSource, Settlement};
use toolaah_ports::Side;
use toolaah_types::{Money, Qty, value_at_rate};

use crate::{BASIS, DAY_RATE, Fake, QTY_7, R1, R2, T1, V1, block_on, ctx, kg, rates, trade};

fn bill_extra(side: Side, invoice_extra: Option<Money>, want_rate: Money, want_src: RateSource) {
    for is_final in [true, false] {
        let fake = Fake::with_trade(trade(side), rates(invoice_extra));
        fake.set_delivered(T1, Qty::from_e4(72_000));

        block_on(fake.core().extra_short(&ctx(), T1, kg(72_000), is_final)).unwrap();

        let saved = fake.saved();
        assert_eq!(saved.len(), 1, "{side:?} {is_final}");
        let Some(Settlement::Extra(bill)) = saved.first() else {
            panic!("expected an extra bill, got {saved:?}");
        };
        assert_eq!(bill.trade_id, T1);
        assert_eq!(bill.extra_qty, Qty::from_e4(2_000));
        assert_eq!(bill.rate, want_rate);
        assert_eq!(bill.rate_source, want_src);
        assert_eq!(
            bill.amount,
            value_at_rate(Qty::from_e4(2_000), want_rate, BASIS).unwrap()
        );
        assert_eq!(bill.expected_version, V1);

        // The trade's own quantity and rate are untouched.
        let row = &fake.committed().trades[&T1];
        assert_eq!(row.qty.value, QTY_7);
        assert_eq!(row.rate, Some(R1));
        assert!(row.settled);
    }
}

#[test]
fn extra_short_at_fr_55_a() {
    for side in [Side::Buy, Side::Sell] {
        // R2 present: bill 0.2 at R2.
        bill_extra(side, Some(R2), R2, RateSource::InvoiceExtra);
        // No invoice extra rate: bill 0.2 at the delivery-day rate.
        bill_extra(side, None, DAY_RATE, RateSource::DeliveryDay);
    }
    // 0.2 kg at 91,000.00 INR/kg is 18,200.00 INR, exact.
    let amount = value_at_rate(Qty::from_e4(2_000), R2, BASIS).unwrap();
    assert_eq!((amount.numer(), amount.denom()), (1_820_000, 1));
}
