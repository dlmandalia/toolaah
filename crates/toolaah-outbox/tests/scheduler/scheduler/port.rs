//! The pass against the `Db`/`Tx`/`Settings`/`Outbox` mocks: due rule, payload, Setting reload,
//! next wake-up (02-prd-channels FR-72; 03-hld-modules §2 M21).

use std::time::Duration;

use toolaah_ports::{Mono, UtcTime};

use crate::{Harness, T0, at, mins, payload, secs, trade};

#[test]
fn scheduler_implements_port_against_mock() {
    let h = Harness::new(Some("45"));
    h.set_trades(vec![
        trade(8, "T-0008", at(T0, secs(1)), false),
        trade(9, "T-0009", T0, true),
        trade(10, r#"A"B\C"#, T0, false),
        trade(7, "T-0007", T0, false),
    ]);
    h.clock.advance(mins(45));

    let out = h.pass().unwrap();
    // 45 min waited is due, 44 min 59 s is not, a reminded trade is skipped; order is (waiting_since, id).
    assert_eq!(out.queued, 2);
    assert_eq!(
        h.payloads(),
        vec![
            r#"{"trade_id":7,"trade_ref":"T-0007","waited_min":45}"#.to_owned(),
            r#"{"trade_id":10,"trade_ref":"A\"B\\C","waited_min":45}"#.to_owned(),
        ]
    );
    // Trade 8 is due 1 s from now: monotonic (45 min) plus 1 s.
    assert_eq!(out.next_wake, Some(Mono::from_duration(mins(45) + secs(1))));
    assert_eq!(h.seen(|s| (s.commit_calls, s.commits_ok)), (1, 1));

    // The Setting is read on every pass: 10 min applies at once.
    h.set_setting(Some("10"));
    h.set_trades(vec![
        trade(7, "T-0007", T0, true),
        trade(8, "T-0008", at(T0, secs(1)), false),
        trade(10, r#"A"B\C"#, T0, true),
        trade(11, "T-0011", at(T0, mins(35)), false),
    ]);
    let out = h.pass().unwrap();
    assert_eq!(out.queued, 2);
    assert_eq!(
        &h.payloads()[2..],
        [payload(8, "T-0008", 44), payload(11, "T-0011", 10)]
    );
    assert_eq!(out.next_wake, None);
    assert_eq!(h.seen(|s| (s.settings_gets, s.commits_ok)), (2, 2));

    // Nothing waiting: no reminder, no wake-up.
    h.set_trades(Vec::new());
    let out = h.pass().unwrap();
    assert_eq!((out.queued, out.next_wake), (0, None));
}

#[test]
fn scheduler_due_edges() {
    let h = Harness::new(Some(" 30\n"));
    let late = UtcTime::from_unix_micros(i64::MAX - 1);
    h.clock.set(at(T0, mins(60)));
    h.set_trades(vec![
        // Listed twice: one reminder only.
        trade(3, "T-0003", T0, false),
        trade(3, "T-0003", T0, false),
        // waiting_since + N overflows: never due, no wake-up from it, no panic.
        trade(4, "T-0004", late, false),
        // waiting_since after now: due 30 min after it.
        trade(5, "T-0005", at(T0, mins(70)), false),
        // Control characters are escaped.
        trade(6, "a\nb\u{1}", at(T0, mins(15)), false),
    ]);
    let out = h.pass().unwrap();
    assert_eq!(out.queued, 2);
    assert_eq!(
        h.payloads(),
        vec![
            payload(3, "T-0003", 60),
            r#"{"trade_id":6,"trade_ref":"a\nb\u0001","waited_min":45}"#.to_owned(),
        ]
    );
    // set() moves wall time only, so monotonic is still zero; trade 5 is due in 40 min.
    assert_eq!(out.next_wake, Some(Mono::from_duration(mins(40))));

    // waited_min is whole minutes, rounded down.
    let h = Harness::new(Some("1"));
    h.set_trades(vec![trade(12, "T-0012", T0, false)]);
    h.clock.advance(mins(2) + Duration::from_micros(59_999_999));
    h.pass().unwrap();
    assert_eq!(h.payloads(), vec![payload(12, "T-0012", 2)]);
}
