//! The `DeliveryNetError` to `toolaah_ports::Error` map: each refusal is `RELEASED_LOCKED` (409)
//! with `"<code> <NAME>"` first in `detail`; a port error passes through unchanged.

use toolaah_delivery::delivery_net::DeliveryNetError;
use toolaah_delivery::pg::map_net_error;
use toolaah_ports::{Error, ErrorCode, FieldErr};

#[test]
fn pg_delivery_net_error_map_refusals_are_released_locked_with_code_in_detail() {
    let cases = [
        (DeliveryNetError::HandoverDone, "2033 NET_HANDOVER_DONE"),
        (DeliveryNetError::Refused, "2030 SHORT_PICK_REFUSED"),
        (
            DeliveryNetError::NetImmut,
            "2024 INVOICE_QUERY_GUARD_TRIPPED",
        ),
        (
            DeliveryNetError::TradeClosedShort,
            "2028 TRADE_CLOSED_SHORT",
        ),
    ];
    for (refusal, prefix) in cases {
        let e = map_net_error(refusal);
        assert_eq!(e.code, ErrorCode::ReleasedLocked);
        assert_eq!(e.code.num(), 2005, "RELEASED_LOCKED, 409 in errors.toml");
        assert!(e.detail.starts_with(prefix), "{prefix}: {}", e.detail);
        assert!(e.fields.is_empty());
    }
}

#[test]
fn pg_delivery_net_error_map_port_error_passes_through() {
    let mut port = Error::new(ErrorCode::Validation, "no allocations to hand over");
    port.fields.push(FieldErr::new("allocations", "required"));
    assert_eq!(map_net_error(DeliveryNetError::Port(port.clone())), port);
    let busy = Error::new(ErrorCode::Busy, "busy");
    assert_eq!(map_net_error(DeliveryNetError::Port(busy.clone())), busy);
}
