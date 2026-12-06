//! 12-delta-v061-api.md §1-§2: the crate-local codes and the one M18 error map. The `Tx` port has no
//! SQLSTATE, so the map reads the constraint or rule name the adapter keeps in `Error.detail`.

use toolaah_delivery::delivery_net::{DeliveryNetError, map_error};
use toolaah_ports::{Error, ErrorCode};

fn db(code: ErrorCode, msg: &str) -> Error {
    Error::new(code, format!("db: error returned from database: {msg}"))
}

/// api §1: 2033 NET_HANDOVER_DONE 409, and the reused 2030 / 2024 / 2028 rows.
#[test]
fn delivery_net_codes_2033_2030_2024_2028() {
    assert_eq!(DeliveryNetError::HANDOVER_DONE_CODE, 2033);
    assert_eq!(DeliveryNetError::HANDOVER_DONE_NAME, "NET_HANDOVER_DONE");
    assert_eq!(DeliveryNetError::HANDOVER_DONE_HTTP_STATUS, 409);
    assert_eq!(DeliveryNetError::REFUSED_CODE, 2030);
    assert_eq!(DeliveryNetError::REFUSED_NAME, "SHORT_PICK_REFUSED");
    assert_eq!(DeliveryNetError::REFUSED_HTTP_STATUS, 409);
    assert_eq!(DeliveryNetError::NET_IMMUT_CODE, 2024);
    assert_eq!(
        DeliveryNetError::NET_IMMUT_NAME,
        "INVOICE_QUERY_GUARD_TRIPPED"
    );
    assert_eq!(DeliveryNetError::NET_IMMUT_HTTP_STATUS, 409);
    assert_eq!(DeliveryNetError::TRADE_CLOSED_SHORT_CODE, 2028);
    assert_eq!(
        DeliveryNetError::TRADE_CLOSED_SHORT_NAME,
        "TRADE_CLOSED_SHORT"
    );
    assert_eq!(DeliveryNetError::TRADE_CLOSED_SHORT_HTTP_STATUS, 409);
    for (e, code, name) in [
        (DeliveryNetError::HandoverDone, 2033, "NET_HANDOVER_DONE"),
        (DeliveryNetError::Refused, 2030, "SHORT_PICK_REFUSED"),
        (
            DeliveryNetError::NetImmut,
            2024,
            "INVOICE_QUERY_GUARD_TRIPPED",
        ),
        (
            DeliveryNetError::TradeClosedShort,
            2028,
            "TRADE_CLOSED_SHORT",
        ),
    ] {
        assert_eq!((e.code(), e.name()), (code, name));
    }
    let busy = DeliveryNetError::Port(Error::new(ErrorCode::Busy, "x"));
    assert_eq!((busy.code(), busy.name()), (3004, "BUSY"));
}

/// api §2: 23505 on the net key -> 2033 (R-5); any other 23505 is not 2033.
#[test]
fn delivery_net_map_23505_net_key_only() {
    let e = db(
        ErrorCode::Internal,
        "duplicate key value violates unique constraint \"delivery_net_do_party_side_commodity_key\"",
    );
    assert_eq!(map_error(e), DeliveryNetError::HandoverDone);
    let other = db(
        ErrorCode::Internal,
        "duplicate key value violates unique constraint \"ux_inv_line_net\"",
    );
    assert_eq!(map_error(other.clone()), DeliveryNetError::Port(other));
}

/// api §2: `toolaah:net_immut` -> 2024; `2028 TRADE_CLOSED_SHORT` (0209 trigger) -> 2028;
/// `toolaah:net_sums` at COMMIT -> INTERNAL (500 + alert); anything else unchanged.
#[test]
fn delivery_net_map_p0001_rules() {
    assert_eq!(
        map_error(db(ErrorCode::Internal, "toolaah:net_immut")),
        DeliveryNetError::NetImmut
    );
    assert_eq!(
        map_error(db(
            ErrorCode::Internal,
            "2028 TRADE_CLOSED_SHORT: trade 7 is closed short (FR-159)"
        )),
        DeliveryNetError::TradeClosedShort
    );
    let sums = map_error(Error::new(
        ErrorCode::Held,
        "COMMIT failed, outcome unknown: error returned from database: toolaah:net_sums",
    ));
    match sums {
        DeliveryNetError::Port(e) => {
            assert_eq!(e.code, ErrorCode::Internal);
            assert!(e.detail.contains("toolaah:net_sums"));
        }
        other => panic!("expected INTERNAL, got {other:?}"),
    }
    for e in [
        Error::new(
            ErrorCode::Busy,
            "db: canceling statement due to lock timeout",
        ),
        Error::new(ErrorCode::RetryExhausted, "db: deadlock detected"),
        Error::new(ErrorCode::ClaimLeaseLost, "claim attempt is not current"),
        Error::new(ErrorCode::ReleasedLocked, "allocation already handed over"),
    ] {
        assert_eq!(map_error(e.clone()), DeliveryNetError::Port(e));
    }
}

/// A port error converts through the same map.
#[test]
fn delivery_net_from_error_uses_the_map() {
    let e: DeliveryNetError = db(ErrorCode::Internal, "toolaah:net_immut").into();
    assert_eq!(e, DeliveryNetError::NetImmut);
}
