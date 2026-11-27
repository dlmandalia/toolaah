//! U1.28 M14 `Series::next` tests (FR-47, FR-99; AT-FR-47-a, AT-FR-99-a).
// `toolaah_ports::Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod support;

use std::collections::BTreeSet;
use std::sync::Barrier;
use std::sync::atomic::Ordering;

use async_trait::async_trait;
use toolaah_docs::series::SeriesNumbers;
use toolaah_ports::{DocKind, Error, ErrorCode, Series, Tx};
use toolaah_types::IssuerId;

use support::{Call, FakeStore, block_on, key, stub_tx};

const FY: &str = "2026-27";

fn next(series: &SeriesNumbers<&FakeStore>, issuer: i64, kind: DocKind, fy: &str) -> i32 {
    let (mut tx, committed) = stub_tx();
    let n = block_on(series.next(&mut tx, IssuerId::new(issuer), kind, fy)).unwrap();
    assert!(!committed.load(Ordering::SeqCst), "next must not commit");
    n
}

#[test]
fn series_at_fr_47_a_seed_issuers_new_fy_cancelled() {
    // Seed: last used 77, so next_no = 78.
    let store = FakeStore::seeded(&[
        (key(1, DocKind::Do, FY), 78),
        (key(1, DocKind::Do, "2025-26"), 412),
    ]);
    let series = SeriesNumbers::new(&store);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 78);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 79);

    // Two issuers on the same kind and fy: own runs, no duplicate, no cross-talk.
    let mut a = Vec::new();
    let mut b = Vec::new();
    for _ in 0..3 {
        a.push(next(&series, 1, DocKind::Do, FY));
        b.push(next(&series, 2, DocKind::Do, FY));
    }
    assert_eq!(a, vec![80, 81, 82]);
    assert_eq!(b, vec![1, 2, 3]);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(83));
    assert_eq!(store.row(&key(2, DocKind::Do, FY)), Some(4));

    // A new fy with no row starts at 1; the old fy's row is unchanged.
    assert_eq!(next(&series, 1, DocKind::Do, "2027-28"), 1);
    assert_eq!(next(&series, 1, DocKind::Do, "2027-28"), 2);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(83));
    assert_eq!(store.row(&key(1, DocKind::Do, "2025-26")), Some(412));

    // Cancelled number is not reused: 78 issued, its doc cancelled (no series call), next is 79.
    let store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), 78)]);
    let series = SeriesNumbers::new(&store);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 78);
    let calls_before = store.calls().len();
    // ... document 78 is cancelled here; nothing touches the series ...
    assert_eq!(store.calls().len(), calls_before);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 79);
}

#[test]
fn series_at_fr_99_a_edited_base_never_reused() {
    let store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), 77)]);
    let series = SeriesNumbers::new(&store);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 77);
    // Edit 1 and edit 2 of DO 77 each take a later call; 77 never comes back.
    let edit1 = next(&series, 1, DocKind::Do, FY);
    let edit2 = next(&series, 1, DocKind::Do, FY);
    assert_eq!((edit1, edit2), (78, 79));
    assert_ne!(edit1, 77);
    assert_ne!(edit2, 77);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(80));
}

#[test]
fn series_kinds_independent() {
    let store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), 50)]);
    let series = SeriesNumbers::new(&store);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 50);
    assert_eq!(next(&series, 1, DocKind::Proforma, FY), 1);
    assert_eq!(next(&series, 1, DocKind::Do, FY), 51);
    assert_eq!(next(&series, 1, DocKind::Proforma, FY), 2);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(52));
    assert_eq!(store.row(&key(1, DocKind::Proforma, FY)), Some(3));
}

/// Test-only port adapter: the integrator's `impl Series` delegates the same way.
struct PortAdapter<'a>(SeriesNumbers<&'a FakeStore>);

#[async_trait]
impl Series for PortAdapter<'_> {
    async fn next(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> Result<i32, Error> {
        self.0.next(tx, issuer_id, kind, fy).await
    }
}

#[test]
fn series_implements_port_against_mock() {
    let store = FakeStore::seeded(&[(key(7, DocKind::Do, FY), 78)]);
    let adapter = PortAdapter(SeriesNumbers::new(&store));
    let port: &dyn Series = &adapter;
    let (mut tx, committed) = stub_tx();

    // Existing row: lock/read, then write.
    let n = block_on(port.next(&mut tx, IssuerId::new(7), DocKind::Do, FY)).unwrap();
    assert_eq!(n, 78);
    // New row: lock/read, then insert next_no = 2.
    let n = block_on(port.next(&mut tx, IssuerId::new(7), DocKind::AuthorityLetter, FY)).unwrap();
    assert_eq!(n, 1);

    assert_eq!(
        store.calls(),
        vec![
            Call::Lock(key(7, DocKind::Do, FY)),
            Call::Write(key(7, DocKind::Do, FY), 79),
            Call::Lock(key(7, DocKind::AuthorityLetter, FY)),
            Call::Insert(key(7, DocKind::AuthorityLetter, FY), 2),
        ]
    );
    assert!(!committed.load(Ordering::SeqCst), "next must not commit");
}

#[test]
fn series_errors_typed_zero_writes() {
    let run = |store: &FakeStore| {
        let (mut tx, committed) = stub_tx();
        let out =
            block_on(SeriesNumbers::new(store).next(&mut tx, IssuerId::new(1), DocKind::Do, FY));
        assert!(!committed.load(Ordering::SeqCst));
        out
    };

    // Lock/read failure (a lock timeout): returned unchanged, 0 inserts, 0 writes.
    let lock_err = Error::new(ErrorCode::Deadline, "lock timeout");
    let mut store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), 10)]);
    store.fail_lock = Some(lock_err.clone());
    assert_eq!(run(&store), Err(lock_err));
    assert_eq!(store.inserts(), 0);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.calls().len(), 1);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(10));

    // Insert loses the first-row race: SERIES_CONFLICT (2007), no retry, 0 writes.
    let mut store = FakeStore::default();
    store.fail_insert = Some(Error::new(ErrorCode::SeriesConflict, "23505 on series"));
    let err = run(&store).unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    assert_eq!(err.code.num(), 2007);
    assert_eq!(store.inserts(), 1);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.calls().len(), 2);

    // Write failure: returned unchanged, no further call (the caller's txn rolls back).
    let write_err = Error::new(ErrorCode::QuorumLost, "standby gone");
    let mut store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), 10)]);
    store.fail_write = Some(write_err.clone());
    assert_eq!(run(&store), Err(write_err));
    assert_eq!(store.inserts(), 0);
    assert_eq!(store.calls().len(), 2);

    // Counter at i32::MAX: INTERNAL, 0 writes, row unchanged.
    let store = FakeStore::seeded(&[(key(1, DocKind::Do, FY), i32::MAX)]);
    assert_eq!(run(&store).unwrap_err().code, ErrorCode::Internal);
    assert_eq!(store.inserts(), 0);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.row(&key(1, DocKind::Do, FY)), Some(i32::MAX));
}

#[test]
fn series_race_parallel_calls_distinct_consecutive() {
    const N: usize = 16;
    const SEED: i32 = 78;
    let store = FakeStore::seeded(&[(key(3, DocKind::Do, FY), SEED)]);
    let series = SeriesNumbers::new(&store);
    let start = Barrier::new(N);
    let got: BTreeSet<i32> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..N)
            .map(|_| {
                s.spawn(|| {
                    let (mut tx, committed) = stub_tx();
                    start.wait();
                    let n = block_on(series.next(&mut tx, IssuerId::new(3), DocKind::Do, FY));
                    assert!(!committed.load(Ordering::SeqCst));
                    n.unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let n = i32::try_from(N).unwrap();
    let want: BTreeSet<i32> = (SEED..SEED + n).collect();
    assert_eq!(got.len(), N, "every call got a distinct number");
    assert_eq!(got, want);
    assert_eq!(store.row(&key(3, DocKind::Do, FY)), Some(SEED + n));
}
