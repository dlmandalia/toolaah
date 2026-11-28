//! AT-FR-17-a: delivered / pending / status follow `trade_delivery_v` (contracts/sql/0003).

use toolaah_trade::create::{DeliveryStatus, delivery};
use toolaah_types::Qty;

#[test]
fn create_at_fr_17_a() {
    // 7 booked, 4 delivered: 3 pending, part delivered.
    let d = delivery(Qty::from_e4(7), Qty::from_e4(4)).unwrap();
    assert_eq!(d.delivered, Qty::from_e4(4));
    assert_eq!(d.pending, Qty::from_e4(3));
    assert_eq!(d.status, DeliveryStatus::PartDelivered);

    let q = Qty::from_e4(70_000);
    let d = delivery(q, Qty::from_e4(0)).unwrap();
    assert_eq!(d.pending, q);
    assert_eq!(d.status, DeliveryStatus::Open);

    let d = delivery(q, q).unwrap();
    assert_eq!(d.pending, Qty::from_e4(0));
    assert_eq!(d.status, DeliveryStatus::Delivered);

    // delivered + pending = qty for every 0 <= delivered <= qty.
    for qty in 1..=40 {
        for delivered in 0..=qty {
            let d = delivery(Qty::from_e4(qty), Qty::from_e4(delivered)).unwrap();
            assert_eq!(d.delivered.e4() + d.pending.e4(), qty, "{qty}/{delivered}");
            let want = if delivered == 0 {
                DeliveryStatus::Open
            } else if delivered < qty {
                DeliveryStatus::PartDelivered
            } else {
                DeliveryStatus::Delivered
            };
            assert_eq!(d.status, want, "{qty}/{delivered}");
        }
    }
}

#[test]
fn create_delivery_overflow_is_internal() {
    let err = delivery(Qty::from_e4(i64::MIN), Qty::from_e4(1)).unwrap_err();
    assert_eq!(err.code, toolaah_ports::ErrorCode::Internal);
}
