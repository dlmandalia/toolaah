//! Every `run_pass` error keeps its `ErrorCode` and writes nothing (04-lld/00-error-codes §1, §3).

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::digest::run_pass;
use toolaah_ports::{ErrorCode, MockDb, MockOutbox};

use crate::{DUE_2026_11_28, Fail, Fakes, at, block_on};

fn digest_assert_zero_writes(fakes: &Fakes, commits: u32) {
    let s = fakes.state();
    assert!(s.committed.is_empty());
    assert!(s.pending.is_empty());
    assert_eq!(s.commits, commits);
}

#[test]
fn digest_errors_typed_zero_writes() {
    let clock = FakeClock::new(at(DUE_2026_11_28 + 60));

    // Empty or blank group id: VALIDATION on group_id, before Db::tx.
    for group in ["", "  \t"] {
        let mut db = MockDb::new();
        db.expect_tx().never();
        let mut outbox = MockOutbox::new();
        outbox.expect_enqueue().never();
        let fakes = Fakes::new();
        let err = block_on(run_pass(&clock, &db, &outbox, &fakes, group)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields.len(), 1);
        assert_eq!(err.fields[0].path, "group_id");
        assert!(fakes.state().queued_checks.is_empty());
    }

    // Each failing step returns its own code unchanged; commit is never reached.
    let cases = [
        Fail {
            tx: Some(ErrorCode::QuorumLost),
            ..Fail::default()
        },
        Fail {
            queued: Some(ErrorCode::Deadline),
            ..Fail::default()
        },
        Fail {
            figures: Some(ErrorCode::RetryExhausted),
            ..Fail::default()
        },
        Fail {
            enqueue: Some(ErrorCode::Busy),
            ..Fail::default()
        },
    ];
    let codes = [
        ErrorCode::QuorumLost,
        ErrorCode::Deadline,
        ErrorCode::RetryExhausted,
        ErrorCode::Busy,
    ];
    for (fail, code) in cases.into_iter().zip(codes) {
        let fakes = Fakes::failing(fail);
        let err = fakes.pass(&clock).unwrap_err();
        assert_eq!(err.code, code);
        digest_assert_zero_writes(&fakes, 0);
    }

    // Commit fails: its code is returned and the row is rolled back.
    let fakes = Fakes::failing(Fail {
        commit: Some(ErrorCode::Held),
        ..Fail::default()
    });
    let err = fakes.pass(&clock).unwrap_err();
    assert_eq!(err.code, ErrorCode::Held);
    assert_eq!(fakes.state().enqueue_calls, 1);
    digest_assert_zero_writes(&fakes, 1);

    // Next-due overflow at the end of time: INTERNAL, no txn.
    let fakes = Fakes::new();
    let end = FakeClock::new(UtcTime::from_unix_micros(i64::MAX));
    let err = fakes.pass(&end).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(fakes.state().tx_opened, 0);
    digest_assert_zero_writes(&fakes, 0);
}
