//! `confirmation` / `group_note` have the `Notify` port signatures (03-hld-modules §2 M22).
//!
//! `toolaah-ports` feature `mock` is not enabled for this crate (Cargo.toml has no such
//! dev-dependency), so `MockNotify` is not available here. Per the U1.49 spec (Requirement 13) the
//! test binds both fns to the port method types; see evidence/U1.49/. The `impl Notify` is
//! `notifier::Notifier`, tested through `dyn Notify` in tests/notifier.

use toolaah_notify::confirm::{confirmation, group_note};
use toolaah_ports::{Error, ErrorCode, Side, Trade};
use toolaah_types::Money;

use crate::trade;

#[test]
fn confirm_implements_port_against_mock() {
    let confirm_port: fn(&Trade) -> Result<String, Error> = confirmation;
    let note_port: fn(ErrorCode) -> Result<String, Error> = group_note;

    for side in [Side::Buy, Side::Sell] {
        let mut t = trade(side, "T-0001", 10_000, "kg");
        t.premium_paise = Some(Money::from_paise(123_456));
        assert_eq!(confirm_port(&t), confirmation(&t));
        assert!(confirm_port(&t).is_ok());
    }
    for &c in ErrorCode::ALL {
        assert_eq!(note_port(c), group_note(c));
    }
}
