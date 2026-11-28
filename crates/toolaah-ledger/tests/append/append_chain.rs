//! AT-FR-2-a (hash chain), AT-NFR-18-a (Err writes nothing) and typed errors on the fake txn.

use bumpalo::Bump;
use toolaah_ledger::append::{GENESIS_HASH, Head, append_event, event_hash_v1};
use toolaah_ports::{ErrorCode, NewEvent, ParseMethod, ParseStamp, Source, UtcTime};
use toolaah_types::{EventSeq, Version};

use crate::fake::{Call, Committed, FakeDb, block_on, full_event, minimal_event};

const ONE_APPEND: [Call; 3] = [Call::LockHead, Call::InsertEvent, Call::UpdateHead];
const FAILURE_POINTS: [(Call, ErrorCode); 3] = [
    (Call::LockHead, ErrorCode::Busy),
    (Call::InsertEvent, ErrorCode::RetryExhausted),
    (Call::UpdateHead, ErrorCode::QuorumLost),
];

fn events() -> [NewEvent; 3] {
    let mut second = minimal_event();
    second.at = UtcTime::from_unix_micros(1_764_000_000_000_001);
    second.actor = "system".into();
    second.source = Source::System;
    second.version = Version::new(2);
    second.parse = Some(ParseStamp::new(ParseMethod::Code, 3));
    [minimal_event(), second, full_event()]
}

/// Commits one append per event and returns the seqs.
fn commit_all(db: &FakeDb, events: &[NewEvent]) -> Vec<EventSeq> {
    events
        .iter()
        .map(|e| {
            let mut tx = db.begin();
            let seq = block_on(append_event(&mut tx, e)).unwrap();
            assert_eq!(tx.calls(), ONE_APPEND);
            tx.commit();
            seq
        })
        .collect()
}

/// The head always matches the last committed event: no event without its head move.
fn assert_consistent(state: &Committed) {
    match state.events.last() {
        Some(last) => assert_eq!(
            state.head,
            Head {
                last_seq: last.seq,
                last_hash: last.hash
            }
        ),
        None => assert_eq!(state.head.last_seq, EventSeq::new(0)),
    }
}

#[test]
fn at_fr_2_a() {
    let db = FakeDb::genesis();
    let events = events();
    let seqs = commit_all(&db, &events);
    assert_eq!(seqs, [1, 2, 3].map(EventSeq::new));

    let state = db.committed();
    assert_eq!(state.events.len(), 3);
    let mut prev = GENESIS_HASH;
    for (i, (row, event)) in state.events.iter().zip(&events).enumerate() {
        assert_eq!(row.seq, EventSeq::new(i as i64 + 1));
        assert_eq!(row.prev_hash, prev);
        assert_eq!(row.reverses_seq, None);
        // Every NewEvent field is stored unchanged.
        assert_eq!(&row.event, event);
        let arena = Bump::new();
        let recomputed = event_hash_v1(
            &row.prev_hash,
            row.seq,
            row.reverses_seq,
            &row.event,
            &arena,
        )
        .unwrap();
        assert_eq!(row.hash, recomputed);
        prev = row.hash;
    }
    assert_eq!(state.events[0].prev_hash, GENESIS_HASH);
    assert_eq!(
        state.head,
        Head {
            last_seq: EventSeq::new(3),
            last_hash: state.events[2].hash
        }
    );
}

#[test]
fn at_nfr_18_a() {
    let events = events();
    for (call, code) in FAILURE_POINTS {
        let db = FakeDb::genesis();
        commit_all(&db, &events[..2]);
        let before = db.committed();

        let mut tx = db.begin().fail_at(call, code);
        let err = block_on(append_event(&mut tx, &events[2])).unwrap_err();
        assert_eq!(err.code, code);
        tx.rollback();
        let after = db.committed();
        assert_eq!(after, before, "failure at {call:?} left a trace");
        assert_consistent(&after);

        // The next append continues the chain with no gap.
        assert_eq!(commit_all(&db, &events[2..]), [EventSeq::new(3)]);
        let state = db.committed();
        assert_eq!(state.events[2].prev_hash, state.events[1].hash);
        assert_consistent(&state);
    }
}

#[test]
fn append_errors_typed_zero_writes() {
    for (call, code) in FAILURE_POINTS {
        let db = FakeDb::genesis();
        let mut tx = db.begin().fail_at(call, code);
        let err = block_on(append_event(&mut tx, &minimal_event())).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.detail, "injected");
        // No store call follows the failing one.
        assert_eq!(tx.calls().last(), Some(&call));
        let n = ONE_APPEND.iter().position(|c| *c == call).unwrap() + 1;
        assert_eq!(tx.calls(), &ONE_APPEND[..n]);
        // Dropping the txn is a rollback: nothing is committed.
        drop(tx);
        assert_eq!(db.committed(), FakeDb::genesis().committed());
    }

    let full = Head {
        last_seq: EventSeq::new(i64::MAX),
        last_hash: [7; 32],
    };
    let db = FakeDb::with_head(full);
    let mut tx = db.begin();
    let err = block_on(append_event(&mut tx, &minimal_event())).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(tx.calls(), [Call::LockHead]);
    tx.commit();
    assert_eq!(db.committed(), FakeDb::with_head(full).committed());
}
