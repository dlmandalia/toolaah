//! Every rejection is a typed `Error`; reply rejections make no port call, and no error saves a number.

use toolaah_asks::contact_ask::{answer_contact_ask, open_contact_ask};
use toolaah_ports::{AskKind, Error, ErrorCode};

use crate::{
    CHAT, MockAsks, MockPartyService, P1, T1, V3, ask, asks_untouched, assert_code,
    assert_number_invalid, block_on, ctx, parties_untouched,
};

fn port_err(code: ErrorCode) -> Error {
    Error::new(code, "from port")
}

#[test]
fn contact_ask_errors_typed_zero_writes() {
    // ---- reply validation: no answer, no add_number ----
    let too_long = format!("9800000001 {}", "x".repeat(4096));
    for reply in [
        "",
        "no number here, call the office",
        "12345 and 6789",
        "9800000001 or 9800000002",
        "+91 98000 00001 / 98000 00002",
        "580000000123",
        "98+00000001",
        too_long.as_str(),
    ] {
        let asks = asks_untouched();
        let parties = parties_untouched();
        let err = block_on(answer_contact_ask(
            &asks,
            &parties,
            &ctx(),
            &ask(),
            V3,
            reply,
        ))
        .unwrap_err();
        assert_number_invalid(&err, reply);
    }

    // ---- Asks::open fails: same error ----
    let mut asks = MockAsks::new();
    asks.expect_open()
        .times(1)
        .returning(|_| Err(port_err(ErrorCode::Validation)));
    asks.expect_answer().never();
    let err = block_on(open_contact_ask(&asks, P1, &[], T1, CHAT, AskKind::File)).unwrap_err();
    assert_eq!(err, port_err(ErrorCode::Validation));
    assert_code(&err, ErrorCode::Validation);

    // ---- Asks::answer fails: same error, no add_number ----
    for code in [ErrorCode::NotFound, ErrorCode::Validation] {
        let mut asks = MockAsks::new();
        asks.expect_open().never();
        asks.expect_answer()
            .times(1)
            .returning(move |_, _, _| Err(port_err(code)));
        let parties = parties_untouched();
        let err = block_on(answer_contact_ask(
            &asks,
            &parties,
            &ctx(),
            &ask(),
            V3,
            "9800000001",
        ))
        .unwrap_err();
        assert_eq!(err, port_err(code));
        assert_code(&err, code);
    }

    // ---- add_number fails: same code, no ContactSaved ----
    for code in [
        ErrorCode::VersionStale,
        ErrorCode::NotFound,
        ErrorCode::Validation,
    ] {
        let mut asks = MockAsks::new();
        asks.expect_open().never();
        asks.expect_answer().times(1).returning(|_, _, _| Ok(()));
        let mut parties = MockPartyService::new();
        parties
            .expect_add_number()
            .times(1)
            .returning(move |_, _, _, _| Err(port_err(code)));
        let res = block_on(answer_contact_ask(
            &asks,
            &parties,
            &ctx(),
            &ask(),
            V3,
            "9800000001",
        ));
        let err = res.unwrap_err();
        assert_eq!(err, port_err(code));
        assert_code(&err, code);
    }
}
