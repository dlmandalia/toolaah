//! AT-FR-65-a: one 21:00 IST digest per day in LKS Bullion (02-prd-channels FR-65).

use std::time::Duration;

use serde_json::Value;
use toolaah_clock::FakeClock;
use toolaah_ports::OutboxKind;

use crate::{DUE_2026_11_28, DUE_2026_11_29, Fakes, GROUP, SECTION_KEYS, at, date};

#[test]
fn digest_at_fr_65_a() {
    let fakes = Fakes::new();
    // 20:59:59 IST: not due yet.
    let clock = FakeClock::new(at(DUE_2026_11_28 - 1));
    let out = fakes.pass(&clock).unwrap();
    assert_eq!(out.queued, None);
    assert_eq!(fakes.state().enqueue_calls, 0);
    assert_eq!(fakes.state().committed.len(), 0);

    // 21:00:00 IST: exactly one digest.
    clock.set(at(DUE_2026_11_28));
    let out = fakes.pass(&clock).unwrap();
    assert_eq!(out.queued.map(|(d, _)| d), Some(date(2026, 11, 28)));
    assert_eq!(fakes.state().enqueue_calls, 1);
    {
        let s = fakes.state();
        assert_eq!(s.committed.len(), 1);
        assert_eq!(s.committed[0].0, OutboxKind::Digest);
    }
    let json = fakes.committed_json();
    assert_eq!(json[0]["date"], "2026-11-28");
    assert_eq!(json[0]["group_id"], GROUP);
    let keys: Vec<&str> = json[0]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, SECTION_KEYS);

    // Three more passes the same evening add none.
    for secs in [1, 90 * 60, 3 * 3600 - 1] {
        clock.set(at(DUE_2026_11_28 + secs));
        let out = fakes.pass(&clock).unwrap();
        assert_eq!(out.queued, None);
    }
    assert_eq!(fakes.state().enqueue_calls, 1);
    assert_eq!(fakes.state().committed.len(), 1);

    // 21:00 IST the next day: exactly one more, with the new date.
    clock.set(at(DUE_2026_11_29));
    let out = fakes.pass(&clock).unwrap();
    assert_eq!(out.queued.map(|(d, _)| d), Some(date(2026, 11, 29)));
    assert_eq!(fakes.state().enqueue_calls, 2);
    assert_eq!(fakes.state().committed.len(), 2);
    assert_eq!(fakes.committed_json()[1]["date"], Value::from("2026-11-29"));
    assert_eq!(out.wait, Duration::from_secs(24 * 3600));
}
