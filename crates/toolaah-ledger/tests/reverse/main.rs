//! U1.3 tests: `reverse` and `verify_chain` against an in-memory store (FR-67).
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod fake;

use async_trait::async_trait;
use fake::{
    Call, FakeStore, HASH_FAILED, INJECTED, Op, block_on, failing_hash, new_event, stub_tx,
    test_hash,
};
use toolaah_ledger::reverse::{
    GENESIS_HASH, Head, VERIFY_BATCH, reverse, verify_chain, verify_chain_batched,
};
use toolaah_ports::{Error, ErrorCode, Ledger, NewEvent, Tx};
use toolaah_types::EventSeq;

fn seq(n: i64) -> EventSeq {
    EventSeq::new(n)
}

fn do_reverse(store: &FakeStore, target: i64) -> Result<EventSeq, Error> {
    let mut tx = stub_tx();
    block_on(reverse(
        store,
        test_hash,
        &mut tx,
        seq(target),
        new_event(100),
    ))
}

fn assert_internal(res: Result<EventSeq, Error>, needles: &[&str]) {
    let err = res.expect_err("expected INTERNAL");
    assert_eq!(err.code, ErrorCode::Internal, "{err}");
    for needle in needles {
        assert!(
            err.detail.contains(needle),
            "detail {:?} lacks {needle:?}",
            err.detail
        );
    }
}

// ---- reverse ------------------------------------------------------------------------------

#[test]
fn reverse_at_fr_67_a_undo_adds_reversing_event_keeps_original() {
    let store = FakeStore::with_chain(3);
    let before_head = store.head_now();
    let original = store.get(2).unwrap();
    let count = store.len();

    let new_seq = do_reverse(&store, 2).unwrap();

    assert_eq!(store.len(), count + 1, "exactly one new event");
    assert_eq!(new_seq, seq(before_head.seq.get() + 1));
    let added = store.get(new_seq.get()).unwrap();
    assert_eq!(added.row.seq, new_seq);
    assert_eq!(added.row.reverses_seq, Some(seq(2)));
    assert_eq!(added.row.prev_hash, before_head.hash);
    assert_eq!(added.row.event, new_event(100));
    assert_eq!(
        added.hash,
        test_hash(&before_head.hash, &added.row).unwrap()
    );
    assert_eq!(
        store.head_now(),
        Head {
            seq: new_seq,
            hash: added.hash
        }
    );
    assert_eq!(store.get(2).unwrap(), original, "original row unchanged");
    assert_eq!(store.inserts(), 1);
    assert_eq!(store.head_updates(), 1);
    assert_eq!(block_on(verify_chain(&store, test_hash)), Ok(new_seq));
}

/// Test-only adapter that serves the `Ledger` port from `reverse` and
/// `verify_chain`; the real `impl Ledger` belongs to the W1 integrator.
struct PortAdapter {
    store: FakeStore,
}

#[async_trait]
impl Ledger for PortAdapter {
    async fn append(&self, _tx: &mut Box<dyn Tx>, _event: NewEvent) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "append is U1.2"))
    }

    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        reverses: EventSeq,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        reverse(&self.store, test_hash, tx, reverses, event).await
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        verify_chain(&self.store, test_hash).await
    }
}

#[test]
fn reverse_implements_port_against_mock() {
    let adapter = PortAdapter {
        store: FakeStore::with_chain(2),
    };
    let ledger: &dyn Ledger = &adapter;
    let mut tx: Box<dyn Tx> = stub_tx();

    let res: Result<EventSeq, toolaah_ports::Error> =
        block_on(ledger.reverse(&mut tx, seq(1), new_event(7)));

    assert_eq!(res, Ok(seq(3)));
    assert_eq!(
        adapter.store.calls(),
        vec![
            Call::Event { seq: 1 },
            Call::Head { in_tx: true },
            Call::Insert { seq: 3 },
            Call::UpdateHead { seq: 3 },
        ],
        "target read -> head read -> insert -> head update"
    );
    assert_eq!(block_on(ledger.verify_chain()), Ok(seq(3)));
    assert_eq!(block_on(tx.commit()), Ok(()));
    assert_eq!(
        block_on(ledger.append(&mut stub_tx(), new_event(8))).map_err(|e| e.code),
        Err(ErrorCode::Internal)
    );
}

#[test]
fn reverse_errors_typed_zero_writes() {
    // Unknown target, and genesis seq 0, which is never an event row.
    for target in [9, 0] {
        let store = FakeStore::with_chain(2);
        let head = store.head_now();
        let err = do_reverse(&store, target).unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound, "target {target}");
        assert!(err.detail.contains(&format!("seq {target}")), "{err}");
        assert_eq!(store.inserts(), 0, "target {target}");
        assert_eq!(store.head_updates(), 0, "target {target}");
        assert_eq!(store.calls(), vec![Call::Event { seq: target }]);
        assert_eq!(store.head_now(), head);
    }

    // Target-read failure and head-read failure: the store's error, no writes.
    for op in [Op::Event, Op::Head] {
        let store = FakeStore::with_chain(2);
        store.fail_on(op);
        let err = do_reverse(&store, 1).unwrap_err();
        assert_eq!(err.code, INJECTED, "{op:?}");
        assert_eq!(store.inserts(), 0, "{op:?}");
        assert_eq!(store.head_updates(), 0, "{op:?}");
    }

    // Insert failure: error returned, the head is not touched.
    let store = FakeStore::with_chain(2);
    let head = store.head_now();
    store.fail_on(Op::Insert);
    let err = do_reverse(&store, 1).unwrap_err();
    assert_eq!(err.code, INJECTED);
    assert_eq!(store.inserts(), 1);
    assert_eq!(store.head_updates(), 0);
    assert_eq!(store.head_now(), head);

    // Head-update failure: error returned; the caller's txn rolls back the insert.
    let store = FakeStore::with_chain(2);
    store.fail_on(Op::UpdateHead);
    let err = do_reverse(&store, 1).unwrap_err();
    assert_eq!(err.code, INJECTED);
    assert_eq!(store.inserts(), 1);
    assert_eq!(store.head_updates(), 1);
    assert_eq!(
        store.calls().last(),
        Some(&Call::UpdateHead { seq: 3 }),
        "no store call after the failed head update"
    );
}

#[test]
fn reverse_hash_rule_error_returned_no_writes() {
    let store = FakeStore::with_chain(2);
    let head = store.head_now();
    let mut tx = stub_tx();
    let err = block_on(reverse(
        &store,
        failing_hash,
        &mut tx,
        seq(1),
        new_event(100),
    ))
    .unwrap_err();
    assert_eq!(err.code, HASH_FAILED, "{err}");
    assert_eq!(store.inserts(), 0);
    assert_eq!(store.head_updates(), 0);
    assert_eq!(
        store.calls(),
        vec![Call::Event { seq: 1 }, Call::Head { in_tx: true }],
        "no store call after the failed hash"
    );
    assert_eq!(store.head_now(), head);

    // verify_chain returns the rule's error too, and writes nothing.
    let store = FakeStore::with_chain(2);
    let err = block_on(verify_chain(&store, failing_hash)).unwrap_err();
    assert_eq!(err.code, HASH_FAILED, "{err}");
    assert_eq!(store.writes(), 0);
}

#[test]
fn reverse_errors_seq_overflow_internal_zero_writes() {
    let store = FakeStore::with_chain(1);
    store.set_head(Head {
        seq: seq(i64::MAX),
        hash: GENESIS_HASH,
    });
    let err = do_reverse(&store, 1).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(store.writes(), 0);
}

// ---- verify_chain -------------------------------------------------------------------------

#[test]
fn verify_chain_reverse_empty_ledger_is_zero() {
    let store = FakeStore::empty();
    assert_eq!(block_on(verify_chain(&store, test_hash)), Ok(seq(0)));
    assert_eq!(
        store.calls(),
        vec![
            Call::EventsAfter {
                after: 0,
                limit: VERIFY_BATCH
            },
            Call::Head { in_tx: false },
        ]
    );
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_good_chain_full_and_partial_batches() {
    // 10 events in batches of 4: two full batches and a partial one.
    let store = FakeStore::with_chain(10);
    assert_eq!(
        block_on(verify_chain_batched(&store, test_hash, 4)),
        Ok(seq(10))
    );
    let reads: Vec<Call> = store
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::EventsAfter { .. }))
        .collect();
    assert_eq!(
        reads,
        vec![
            Call::EventsAfter { after: 0, limit: 4 },
            Call::EventsAfter { after: 4, limit: 4 },
            Call::EventsAfter { after: 8, limit: 4 },
        ]
    );
    assert_eq!(store.writes(), 0);

    // An exact multiple of the batch ends on an empty read.
    let store = FakeStore::with_chain(8);
    assert_eq!(
        block_on(verify_chain_batched(&store, test_hash, 4)),
        Ok(seq(8))
    );
    assert_eq!(
        store.calls().iter().rev().nth(1),
        Some(&Call::EventsAfter { after: 8, limit: 4 })
    );
    assert_eq!(store.writes(), 0);

    // Batch size 0 is read as 1, so the walk still makes progress.
    let store = FakeStore::with_chain(2);
    assert_eq!(
        block_on(verify_chain_batched(&store, test_hash, 0)),
        Ok(seq(2))
    );
    assert_eq!(store.calls()[0], Call::EventsAfter { after: 0, limit: 1 });

    // The default batch size covers a chain longer than one batch.
    let n = i64::try_from(VERIFY_BATCH).unwrap() + 3;
    let store = FakeStore::with_chain(n);
    assert_eq!(block_on(verify_chain(&store, test_hash)), Ok(seq(n)));
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_seq_gap_is_internal() {
    let store = FakeStore::with_chain(6);
    store.remove(4);
    assert_internal(
        block_on(verify_chain_batched(&store, test_hash, 4)),
        &["seq 5", "gap"],
    );
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_wrong_prev_hash_is_internal() {
    let store = FakeStore::with_chain(5);
    let mut ev = store.get(3).unwrap();
    ev.row.prev_hash = [7; 32];
    store.put(ev);
    assert_internal(
        block_on(verify_chain(&store, test_hash)),
        &["seq 3", "prev_hash"],
    );
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_wrong_hash_is_internal() {
    let store = FakeStore::with_chain(5);
    let mut ev = store.get(4).unwrap();
    ev.hash = [9; 32];
    store.put(ev);
    assert_internal(
        block_on(verify_chain(&store, test_hash)),
        &["seq 4", "hash mismatch"],
    );
    assert_eq!(store.writes(), 0);

    // A changed column (here the reversal link) breaks the stored hash too.
    let store = FakeStore::with_chain(5);
    let mut ev = store.get(2).unwrap();
    ev.row.reverses_seq = Some(seq(1));
    store.put(ev);
    assert_internal(
        block_on(verify_chain(&store, test_hash)),
        &["seq 2", "hash mismatch"],
    );
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_head_mismatch_is_internal() {
    let store = FakeStore::with_chain(3);
    let head = store.head_now();
    store.set_head(Head {
        seq: seq(4),
        hash: head.hash,
    });
    assert_internal(
        block_on(verify_chain(&store, test_hash)),
        &["head", "seq 4", "seq 3"],
    );
    assert_eq!(store.writes(), 0);

    let store = FakeStore::with_chain(3);
    store.set_head(Head {
        seq: seq(3),
        hash: [1; 32],
    });
    assert_internal(block_on(verify_chain(&store, test_hash)), &["head", "hash"]);
    assert_eq!(store.writes(), 0);
}

#[test]
fn verify_chain_reverse_store_read_failure_passes_through() {
    for op in [Op::EventsAfter, Op::Head] {
        let store = FakeStore::with_chain(3);
        store.fail_on(op);
        let err = block_on(verify_chain(&store, test_hash)).unwrap_err();
        assert_eq!(err.code, INJECTED, "{op:?}");
        assert_eq!(store.writes(), 0, "{op:?}");
    }
}
