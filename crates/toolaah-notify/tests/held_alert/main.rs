//! U2.47 `held_alert` tests: kind strings, insert-once raise, retire.

use toolaah_notify::held_alert::{
    HeldAlertKind, HeldAlertStore, MemHeldAlertStore, Raise, raise, retire,
};
use toolaah_ports::UtcTime;

const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);
const T1: UtcTime = UtcTime::from_unix_micros(1_795_737_660_000_000);

#[test]
fn held_alert_kind_strings() {
    assert_eq!(HeldAlertKind::Held.as_str(), "held");
    assert_eq!(HeldAlertKind::SendUnknown.as_str(), "send_unknown");
    assert_eq!(HeldAlertKind::Unhanded60s.as_str(), "unhanded_60s");
}

#[test]
fn held_alert_raise_then_repeat_is_already_raised() {
    let mut store = MemHeldAlertStore::default();
    assert_eq!(
        raise(&mut store, 1, HeldAlertKind::Held, T0).unwrap(),
        Raise::Raised
    );
    let before = store.clone();
    assert_eq!(
        raise(&mut store, 1, HeldAlertKind::Held, T1).unwrap(),
        Raise::AlreadyRaised
    );
    assert_eq!(store, before, "a repeat changes nothing");
    assert_eq!(store.alerts[0].at, T0);
    assert_eq!(
        raise(&mut store, 1, HeldAlertKind::SendUnknown, T1).unwrap(),
        Raise::Raised
    );
    assert_eq!(
        raise(&mut store, 2, HeldAlertKind::Held, T1).unwrap(),
        Raise::Raised
    );
    assert_eq!(store.alerts.len(), 3);
}

#[test]
fn held_alert_retire_sets_retired_at_once() {
    let mut store = MemHeldAlertStore::default();
    raise(&mut store, 1, HeldAlertKind::Held, T0).unwrap();
    raise(&mut store, 1, HeldAlertKind::Unhanded60s, T0).unwrap();
    raise(&mut store, 2, HeldAlertKind::Held, T0).unwrap();
    assert_eq!(retire(&mut store, 1, T1).unwrap(), 2);
    assert!(store.alerts[..2].iter().all(|a| a.retired_at == Some(T1)));
    assert_eq!(store.alerts[2].retired_at, None);
    assert_eq!(store.retire(1, T1).unwrap(), 0, "already retired");
}
