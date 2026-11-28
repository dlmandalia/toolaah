//! AT-FR-72-a: no premium after 30 min gives exactly 1 reminder (02-prd-channels FR-72).

use crate::{Harness, T0, mins, payload, secs, trade};

#[test]
fn at_fr_72_a() {
    // N not set (Settings NOT_FOUND): the default 30 min applies.
    let h = Harness::new(None);
    h.set_trades(vec![trade(1, "T-0001", T0, false)]);

    // T+29 min 59 s: not due yet.
    h.clock.advance(mins(30) - secs(1));
    assert_eq!(h.pass().unwrap().queued, 0);
    assert!(h.payloads().is_empty());

    // T+30 min: exactly one reminder.
    h.clock.advance(secs(1));
    assert_eq!(h.pass().unwrap().queued, 1);
    assert_eq!(h.payloads(), vec![payload(1, "T-0001", 30)]);

    // Second and third passes: the source now reports the trade as reminded.
    h.set_trades(vec![trade(1, "T-0001", T0, true)]);
    for _ in 0..2 {
        h.clock.advance(mins(1));
        assert_eq!(h.pass().unwrap().queued, 0);
    }
    assert_eq!(h.payloads().len(), 1);

    // A trade whose premium arrives before 30 min drops off the list: no reminder.
    let h = Harness::new(None);
    h.set_trades(vec![trade(2, "T-0002", T0, false)]);
    h.clock.advance(mins(10));
    assert_eq!(h.pass().unwrap().queued, 0);
    h.set_trades(Vec::new());
    h.clock.advance(mins(25));
    let out = h.pass().unwrap();
    assert_eq!(out.queued, 0);
    assert_eq!(out.next_wake, None);
    assert!(h.payloads().is_empty());
}
