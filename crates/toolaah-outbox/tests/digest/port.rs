//! `run_pass` against the `Db`/`Tx`/`Outbox` ports: payload, due rule, next wake-up (FR-65; sql/0012).

use std::time::Duration;

use serde_json::{Value, json};
use toolaah_clock::FakeClock;
use toolaah_outbox::digest::{
    DIGEST_HOUR_IST, DIGEST_MINUTE_IST, DayFigures, IST_OFFSET_MINUTES, run_pass,
};
use toolaah_ports::{MockDb, MockOutbox};

use crate::*;

fn fixture_figures() -> DayFigures {
    DayFigures {
        bookings: section(2, &["T-101", "T-102"]),
        fixes: section(1, &["F-7"]),
        allocations: section(0, &[]),
        dos: section(1, &["DO-3"]),
        holds: section(0, &[]),
        awaiting_premium: section(3, &["T-90", "T-91", "T-92"]),
        open_questions: section(1, &["Q-12"]),
        ui_edits: section(0, &[]),
    }
}

fn digest_pass_payload_for(figures: DayFigures, now: i64) -> Value {
    let fakes = Fakes::new();
    fakes.state().figures = figures;
    let clock = FakeClock::new(at(now));
    fakes.pass(&clock).unwrap();
    assert_eq!(fakes.state().commits, 1);
    fakes.committed_json().remove(0)
}

fn digest_next_due(now: i64) -> (i64, Duration) {
    let fakes = Fakes::new();
    let out = fakes.pass(&FakeClock::new(at(now))).unwrap();
    (out.next_due.unix_micros() / 1_000_000, out.wait)
}

#[test]
fn digest_implements_port_against_mock() {
    assert_eq!((DIGEST_HOUR_IST, DIGEST_MINUTE_IST), (21, 0));
    assert_eq!(IST_OFFSET_MINUTES, 5 * 60 + 30);

    // Exact payload for a fixture day.
    let got = digest_pass_payload_for(fixture_figures(), DUE_2026_11_28);
    let text = "Daily digest 2026-11-28\n\
                Bookings: 2\n- T-101\n- T-102\n\
                Fixes: 1\n- F-7\n\
                Allocations: 0\n- none\n\
                DOs: 1\n- DO-3\n\
                Holds: 0\n- none\n\
                Awaiting premium: 3\n- T-90\n- T-91\n- T-92\n\
                Open questions: 1\n- Q-12\n\
                UI edits: 0\n- none";
    let want = json!({
        "date": "2026-11-28",
        "group_id": GROUP,
        "sections": [
            {"key": "bookings", "title": "Bookings", "count": 2, "refs": ["T-101", "T-102"]},
            {"key": "fixes", "title": "Fixes", "count": 1, "refs": ["F-7"]},
            {"key": "allocations", "title": "Allocations", "count": 0, "refs": []},
            {"key": "dos", "title": "DOs", "count": 1, "refs": ["DO-3"]},
            {"key": "holds", "title": "Holds", "count": 0, "refs": []},
            {"key": "awaiting_premium", "title": "Awaiting premium", "count": 3, "refs": ["T-90", "T-91", "T-92"]},
            {"key": "open_questions", "title": "Open questions", "count": 1, "refs": ["Q-12"]},
            {"key": "ui_edits", "title": "UI edits", "count": 0, "refs": []},
        ],
        "text": text,
    });
    assert_eq!(got, want);
    // Deterministic for the same inputs.
    assert_eq!(
        digest_pass_payload_for(fixture_figures(), DUE_2026_11_28),
        want
    );

    // Empty day: still a digest, eight zero sections, every block "- none".
    let empty = digest_pass_payload_for(DayFigures::default(), DUE_2026_11_28);
    let sections = empty["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 8);
    for (s, key) in sections.iter().zip(SECTION_KEYS) {
        assert_eq!(s["key"], key);
        assert_eq!(s["count"], 0);
        assert_eq!(s["refs"], json!([]));
    }
    assert_eq!(
        empty["text"],
        "Daily digest 2026-11-28\nBookings: 0\n- none\nFixes: 0\n- none\nAllocations: 0\n- none\n\
         DOs: 0\n- none\nHolds: 0\n- none\nAwaiting premium: 0\n- none\nOpen questions: 0\n- none\n\
         UI edits: 0\n- none"
    );

    // Late start at 21:40 queues today only, with figures up to now.
    let fakes = Fakes::new();
    let late = DUE_2026_11_28 + 40 * 60;
    let out = fakes.pass(&FakeClock::new(at(late))).unwrap();
    assert_eq!(out.queued.map(|(d, _)| d), Some(date(2026, 11, 28)));
    {
        let s = fakes.state();
        assert_eq!(s.committed.len(), 1);
        assert_eq!(s.queued_checks, vec![date(2026, 11, 28)]);
        assert_eq!(s.figure_calls, vec![(date(2026, 11, 28), at(late))]);
    }

    // Before 21:00 no txn: the port mocks fail the test on any call.
    let mut db = MockDb::new();
    db.expect_tx().never();
    let mut outbox = MockOutbox::new();
    outbox.expect_enqueue().never();
    let fakes = Fakes::new();
    let clock = FakeClock::new(at(DUE_2026_11_28 - 11 * 3600));
    let out = block_on(run_pass(&clock, &db, &outbox, &fakes, GROUP)).unwrap();
    assert_eq!(out.queued, None);
    assert!(fakes.state().queued_checks.is_empty());

    // next_due / wait: 10:00 IST -> today 21:00; 21:00 and 23:00 -> tomorrow 21:00.
    assert_eq!(
        digest_next_due(DUE_2026_11_28 - 11 * 3600),
        (DUE_2026_11_28, Duration::from_secs(11 * 3600))
    );
    assert_eq!(
        digest_next_due(DUE_2026_11_28),
        (DUE_2026_11_29, Duration::from_secs(24 * 3600))
    );
    assert_eq!(
        digest_next_due(DUE_2026_11_28 + 2 * 3600),
        (DUE_2026_11_29, Duration::from_secs(22 * 3600))
    );
    // One microsecond before 21:00 is not due.
    let fakes = Fakes::new();
    let clock = FakeClock::new(at(DUE_2026_11_28));
    clock.set(toolaah_clock::UtcTime::from_unix_micros(
        DUE_2026_11_28 * 1_000_000 - 1,
    ));
    let out = fakes.pass(&clock).unwrap();
    assert_eq!(out.queued, None);
    assert_eq!(out.wait, Duration::from_micros(1));
    assert_eq!(fakes.state().tx_opened, 0);

    // Rollovers: month end, year end, leap day in and out.
    for (today, tomorrow) in [
        (DUE_2027_01_31, DUE_2027_02_01),
        (DUE_2027_12_31, DUE_2028_01_01),
        (DUE_2028_02_28, DUE_2028_02_29),
        (DUE_2028_02_29, DUE_2028_03_01),
    ] {
        assert_eq!(digest_next_due(today).0, tomorrow);
        assert_eq!(digest_next_due(today - 60).0, today);
    }

    // 00:10 IST on 29 Nov is still 28 Nov in UTC: the IST date rules.
    let fakes = Fakes::new();
    let out = fakes
        .pass(&FakeClock::new(at(DUE_2026_11_28 + 3 * 3600 + 10 * 60)))
        .unwrap();
    assert_eq!(out.queued, None);
    assert_eq!(out.next_due, at(DUE_2026_11_29));
    assert_eq!(fakes.state().tx_opened, 0);
}
