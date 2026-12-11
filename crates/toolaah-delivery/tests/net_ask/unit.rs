//! The pure parts: the stored fix answer, the net event `after` JSON and the api §2 error map
//! (Req 11, 15, 17).

use toolaah_delivery::net_ask::{
    NO_INVOICE, NetAskError, NetEventKeys, NetMember, fix_answer_json, map_error,
    net_extra_billed_event, net_short_carry_fwd_event, parse_fix_answer_json,
};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{Money, TradeId, Version};

use crate::*;

#[test]
fn net_ask_fix_answer_json_round_trip() {
    assert_eq!(fix_answer_json(FIX), FIX_JSON);
    assert_eq!(parse_fix_answer_json(FIX_JSON), Some(FIX));
    // jsonb prints `": "` and `", "`, in its own key order.
    assert_eq!(
        parse_fix_answer_json(
            r#"{"fix_mcx_p": 15200000, "fix_rate_p": 15250000, "fix_prem_p": 50000}"#
        ),
        Some(FIX)
    );
    let neg = (
        Money::from_paise(15_200_000),
        Money::from_paise(-40_000),
        Money::from_paise(15_160_000),
    );
    assert_eq!(parse_fix_answer_json(&fix_answer_json(neg)), Some(neg));
    for bad in [
        "",
        "{}",
        r#"{"fix_mcx_p":1,"fix_prem_p":1}"#,
        r#"{"fix_mcx_p":1,"fix_prem_p":1,"fix_rate_p":3}"#,
        r#"{"fix_mcx_p":1,"fix_prem_p":1,"fix_rate_p":2,"x":1}"#,
        r#"{"fix_mcx_p":1,"fix_mcx_p":1,"fix_rate_p":2}"#,
        r#"{"fix_mcx_p":1.5,"fix_prem_p":1,"fix_rate_p":2}"#,
        r#"{"pick":"carry"}"#,
    ] {
        assert_eq!(parse_fix_answer_json(bad), None, "{bad}");
    }
}

#[test]
fn net_ask_event_after_key_order() {
    let ctx = wa_ctx("m");
    let m = NetMember {
        trade_id: TradeId::new(T1),
        version: Version::new(3),
    };
    let keys = NetEventKeys {
        net_id: NET,
        inv_no: "A\"B",
        petis: 2,
        net_e4: 500,
    };
    let e = net_extra_billed_event(AT, &ctx, m, &keys, Money::from_paise(9)).unwrap();
    assert_eq!(
        e.after.as_deref(),
        Some(
            r#"{"kind":"EXTRA_BILLED","net_id":7,"inv_no":"A\"B","petis_combined":2,"net_e4":500,"rate_paise":9,"fix_p":9}"#
        )
    );
    assert_eq!(e.msg_id.as_deref(), Some("wamid.m"));
    let keys = NetEventKeys {
        inv_no: NO_INVOICE,
        net_e4: -2_000,
        ..keys
    };
    let e = net_short_carry_fwd_event(AT, &ctx, m, &keys, 1_000).unwrap();
    assert_eq!(
        e.after.as_deref(),
        Some(
            r#"{"kind":"SHORT_CARRY_FWD","net_id":7,"inv_no":"-","petis_combined":2,"net_e4":-2000,"net_short_e4":1000}"#
        )
    );
    assert!(!e.after.unwrap().contains("rate"));
    assert_eq!(
        net_short_carry_fwd_event(AT, &ctx, m, &keys, 0)
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
}

#[test]
fn net_ask_error_map() {
    for detail in [
        "db: P0001 toolaah:net_immut",
        "db: P0001 toolaah:invoice_issued",
    ] {
        let e = map_error(Error::new(ErrorCode::Internal, detail));
        assert_eq!(e.code(), 2024, "{detail}");
        assert_eq!(e.name(), "INVOICE_QUERY_GUARD_TRIPPED");
        let NetAskError::Port(inner) = e else {
            panic!("2024 stays a port error");
        };
        assert!(inner.detail.starts_with("2024 "));
    }
    for index in [
        "ux_event_net",
        "ux_note_net_issued",
        "ux_ask_open_net",
        "ux_inv_line_net",
    ] {
        let e = map_error(Error::new(
            ErrorCode::Internal,
            format!("db: 23505 duplicate key value violates unique constraint \"{index}\""),
        ));
        let NetAskError::Port(inner) = e else {
            panic!("23505 is a port error");
        };
        assert_eq!(inner.code, ErrorCode::Internal);
        assert!(inner.detail.starts_with("alert: "), "{index}");
    }
    let busy = Error::new(ErrorCode::Busy, "db: lock timeout");
    assert_eq!(map_error(busy.clone()), NetAskError::Port(busy));
    assert_eq!(NetAskError::Refused.code(), 2030);
    assert_eq!(NetAskError::RateIncomplete.code(), 2031);
    assert_eq!(NetAskError::HTTP_STATUS, 409);
}
