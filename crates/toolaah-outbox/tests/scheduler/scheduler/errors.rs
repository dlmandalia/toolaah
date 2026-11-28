//! Every failure is the typed `toolaah-ports` error, and nothing is committed (04-lld/00-error-codes §1).

use toolaah_outbox::scheduler::REMINDER_MIN_KEY;
use toolaah_ports::ErrorCode;

use crate::{Faults, Harness, T0, at, mins, trade};

/// A harness at T0+60 min with three due trades.
fn due3(setting: Option<&str>, faults: Faults) -> Harness {
    let h = Harness::new(setting);
    h.set_trades(vec![
        trade(1, "T-0001", T0, false),
        trade(2, "T-0002", at(T0, mins(1)), false),
        trade(3, "T-0003", at(T0, mins(2)), false),
    ]);
    h.clock.advance(mins(60));
    h.set_faults(faults);
    h
}

#[test]
fn scheduler_errors_typed_zero_writes() {
    // Bad Setting values: VALIDATION on reminder.premium_min, before any txn.
    for bad in [
        "0",
        "-5",
        "30.5",
        "\"30\"",
        "abc",
        "",
        "045",
        "1e2",
        "4294967296",
    ] {
        let h = due3(Some(bad), Faults::default());
        let err = h.pass().unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "value {bad:?}");
        assert_eq!(err.fields.len(), 1, "value {bad:?}");
        assert_eq!(err.fields[0].path, REMINDER_MIN_KEY);
        assert_eq!(
            h.seen(|s| (s.tx_calls, s.enqueues.len(), s.commits_ok)),
            (0, 0, 0)
        );
    }

    // A Settings error other than NOT_FOUND comes back unchanged.
    let h = due3(
        Some("30"),
        Faults {
            settings: Some(ErrorCode::Internal),
            ..Faults::default()
        },
    );
    assert_eq!(h.pass().unwrap_err().code, ErrorCode::Internal);
    assert_eq!(h.seen(|s| (s.tx_calls, s.commits_ok)), (0, 0));

    // db.tx fails.
    let h = due3(
        None,
        Faults {
            tx: Some(ErrorCode::QuorumLost),
            ..Faults::default()
        },
    );
    assert_eq!(h.pass().unwrap_err().code, ErrorCode::QuorumLost);
    assert_eq!(
        h.seen(|s| (s.list_calls, s.enqueues.len(), s.commit_calls)),
        (0, 0, 0)
    );

    // list fails: no enqueue, no commit.
    let h = due3(
        None,
        Faults {
            list: Some(ErrorCode::Deadline),
            ..Faults::default()
        },
    );
    assert_eq!(h.pass().unwrap_err().code, ErrorCode::Deadline);
    assert_eq!(h.seen(|s| (s.enqueues.len(), s.commit_calls)), (0, 0));

    // The second of three enqueues fails: no third enqueue, no commit.
    let h = due3(
        None,
        Faults {
            enqueue: Some((2, ErrorCode::Busy)),
            ..Faults::default()
        },
    );
    assert_eq!(h.pass().unwrap_err().code, ErrorCode::Busy);
    assert_eq!(h.seen(|s| (s.enqueues.len(), s.commit_calls)), (2, 0));

    // commit fails.
    let h = due3(
        None,
        Faults {
            commit: Some(ErrorCode::Held),
            ..Faults::default()
        },
    );
    assert_eq!(h.pass().unwrap_err().code, ErrorCode::Held);
    assert_eq!(
        h.seen(|s| (s.enqueues.len(), s.commit_calls, s.commits_ok)),
        (3, 1, 0)
    );
}
