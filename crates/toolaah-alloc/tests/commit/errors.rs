//! One case per failure point: typed error, nothing committed, later steps never run.

use std::sync::Arc;

use toolaah_alloc::commit::{CommitStore, Committer, RunSnapshot, SavedAllocation};
use toolaah_ports::{
    Error, ErrorCode, MockAllocEngine, MockDb, MockExcessLedger, MockLedger, MockTx, Plan,
    SolveErr, Tx,
};
use toolaah_types::{AllocationId, BarId, Qty};

use crate::support::{
    Calls, Conn, FakeDb, FixedClock, FixedEngine, MockStore, RowState, SILVER, ctx, err,
    first_field, plan, run, silver_plan, silver_snapshot, snapshot, trade,
};

/// Runs one failing commit on the fake and checks the committed state did not move.
async fn fail(db: &FakeDb, conn: &Conn, result: Result<Plan, SolveErr>, peti: u32) -> Error {
    let before = db.committed();
    let e = conn
        .committer(result)
        .commit(&ctx(), run(peti))
        .await
        .unwrap_err();
    assert_eq!(db.committed(), before, "committed state unchanged");
    assert_eq!(db.held(), 0, "the dropped txn released its bars");
    e
}

fn fake(snap: RunSnapshot) -> (FakeDb, Conn) {
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    (db, conn)
}

/// A committer whose store is the mock and whose other ports are the fake.
fn with_store(store: MockStore, conn: &Conn) -> Committer<MockStore> {
    Committer::new(
        store,
        Arc::new(conn.clone()),
        Arc::new(FixedEngine {
            result: Ok(silver_plan()),
            calls: conn.calls.clone(),
        }),
        Arc::new(conn.clone()),
        Arc::new(conn.clone()),
        Arc::new(FixedClock),
    )
}

fn silver_store(saved: Vec<SavedAllocation>) -> MockStore {
    let mut store = MockStore::new();
    store.expect_snapshot().returning(|_| Ok(silver_snapshot()));
    store.expect_save().return_once(move |_, _| Ok(saved));
    store
}

async fn fake_cases() {
    // peti 0: VALIDATION on `peti`, no port called.
    let (db, conn) = fake(silver_snapshot());
    let e = fail(&db, &conn, Ok(silver_plan()), 0).await;
    assert_eq!(
        (e.code, first_field(&e)),
        (ErrorCode::Validation, Some("peti"))
    );
    assert_eq!(conn.calls(), Calls::default());

    // snapshot error: unchanged, no solve, no tx.
    let (db, mut conn) = fake(silver_snapshot());
    conn.faults.snapshot = Some(err(ErrorCode::QuorumLost));
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e, err(ErrorCode::QuorumLost));
    assert_eq!((conn.calls().solve, conn.calls().tx), (0, 0));

    // Solver errors: before BEGIN, so no tx.
    for (solve_err, code) in [
        (SolveErr::Infeasible, ErrorCode::Validation),
        (SolveErr::TooMany(101), ErrorCode::Validation),
        (SolveErr::Deadline, ErrorCode::Deadline),
    ] {
        let (db, conn) = fake(silver_snapshot());
        let e = fail(&db, &conn, Err(solve_err), 2).await;
        assert_eq!(e.code, code, "{solve_err:?}");
        if code == ErrorCode::Validation {
            assert_eq!(first_field(&e), Some("peti"), "{solve_err:?}");
        }
        assert_eq!(
            (conn.calls().solve, conn.calls().tx),
            (1, 0),
            "{solve_err:?}"
        );
    }

    // Plan defects: INTERNAL, no tx.
    let mut no_meta = silver_snapshot();
    no_meta.bars.retain(|b| b.bar_id != BarId::new(102));
    let mut no_version = silver_snapshot();
    no_version.trades.clear();
    let pinned_bar = snapshot(
        &[trade(11, 501), trade(12, 503)],
        &[],
        &[(105, 12, SILVER, Qty::from_e4(300_000))],
    );
    for (name, snap, solved, peti) in [
        (
            "duplicate bar",
            silver_snapshot(),
            plan(&[(101, 11, false), (101, 11, false)]),
            2,
        ),
        (
            "unknown bar",
            silver_snapshot(),
            plan(&[(999, 11, false)]),
            2,
        ),
        (
            "unknown trade",
            silver_snapshot(),
            plan(&[(101, 99, false)]),
            2,
        ),
        ("new lines > peti", silver_snapshot(), silver_plan(), 1),
        ("no bar metadata", no_meta, silver_plan(), 2),
        ("no trade version", no_version, silver_plan(), 2),
        (
            "new line on a pinned bar",
            pinned_bar,
            plan(&[(105, 11, false)]),
            2,
        ),
    ] {
        let (db, conn) = fake(snap);
        let e = fail(&db, &conn, Ok(solved), peti).await;
        assert_eq!(e.code, ErrorCode::Internal, "{name}");
        assert_eq!(conn.calls().tx, 0, "{name}");
    }

    // db.tx() fails: unchanged, no save.
    let (db, mut conn) = fake(silver_snapshot());
    conn.faults.tx = Some(err(ErrorCode::QuorumLost));
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e, err(ErrorCode::QuorumLost));
    assert_eq!(conn.calls().save, 0);

    // save: a live row on bar 102 (BAR_ALLOCATED), then a changed trade version (VERSION_STALE).
    let (db, conn) = fake(silver_snapshot());
    db.seed(102, 99, RowState::Committed);
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e.code, ErrorCode::BarAllocated);
    let (db, stale) = fake(silver_snapshot());
    db.set_version(11, 4);
    let e = fail(&db, &stale, Ok(silver_plan()), 2).await;
    assert_eq!(e.code, ErrorCode::VersionStale);
    for c in [conn.calls(), stale.calls()] {
        assert_eq!((c.save, c.post, c.append, c.commit), (1, 0, 0, 0));
    }

    // post fails: unchanged, no append, no commit.
    let (db, mut conn) = fake(silver_snapshot());
    conn.faults.post = Some(err(ErrorCode::RetryExhausted));
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e, err(ErrorCode::RetryExhausted));
    assert_eq!(
        (conn.calls().post, conn.calls().append, conn.calls().commit),
        (1, 0, 0)
    );

    // append fails: unchanged, no commit.
    let (db, mut conn) = fake(silver_snapshot());
    conn.faults.append = Some(err(ErrorCode::RetryExhausted));
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e, err(ErrorCode::RetryExhausted));
    assert_eq!(
        (conn.calls().post, conn.calls().append, conn.calls().commit),
        (2, 1, 0)
    );

    // Excess overflow: weight - package does not fit i64.
    let overflow = snapshot(
        &[trade(11, 501)],
        &[(101, i64::MIN, SILVER, Qty::from_e4(1))],
        &[],
    );
    let (db, conn) = fake(overflow);
    let e = fail(&db, &conn, Ok(plan(&[(101, 11, false)])), 1).await;
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(
        (conn.calls().save, conn.calls().post, conn.calls().commit),
        (1, 0, 0)
    );

    // tx.commit() fails: returned unchanged, nothing visible.
    let (db, mut conn) = fake(silver_snapshot());
    conn.faults.commit = Some(err(ErrorCode::Held));
    let e = fail(&db, &conn, Ok(silver_plan()), 2).await;
    assert_eq!(e, err(ErrorCode::Held));
    assert_eq!(conn.calls().commit, 1);
}

async fn store_bug_cases() {
    // save returns fewer rows than asked, or a bar it was not given: INTERNAL, no commit.
    let one = vec![SavedAllocation {
        alloc_id: AllocationId::new(1),
        bar_id: BarId::new(101),
    }];
    let foreign = vec![
        SavedAllocation {
            alloc_id: AllocationId::new(1),
            bar_id: BarId::new(101),
        },
        SavedAllocation {
            alloc_id: AllocationId::new(2),
            bar_id: BarId::new(777),
        },
    ];
    for (name, saved) in [("short save", one), ("foreign bar", foreign)] {
        let (db, conn) = fake(silver_snapshot());
        let before = db.committed();
        let e = with_store(silver_store(saved), &conn)
            .commit(&ctx(), run(2))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal, "{name}");
        assert_eq!(db.committed(), before, "{name}");
        assert_eq!((conn.calls().append, conn.calls().commit), (0, 0), "{name}");
    }
}

/// Mock committer with every write expectation left to the caller.
fn mocks(
    store: MockStore,
    engine: MockAllocEngine,
    db: MockDb,
    excess: MockExcessLedger,
    ledger: MockLedger,
) -> Committer<impl CommitStore> {
    Committer::new(
        store,
        Arc::new(db),
        Arc::new(engine),
        Arc::new(excess),
        Arc::new(ledger),
        Arc::new(FixedClock),
    )
}

async fn mock_cases() {
    // peti 0: no port is called at all.
    let mut store = MockStore::new();
    store.expect_snapshot().never();
    store.expect_save().never();
    let mut engine = MockAllocEngine::new();
    engine.expect_solve().never();
    let mut db = MockDb::new();
    db.expect_tx().never();
    let e = mocks(
        store,
        engine,
        db,
        MockExcessLedger::new(),
        MockLedger::new(),
    )
    .commit(&ctx(), run(0))
    .await
    .unwrap_err();
    assert_eq!(
        (e.code, first_field(&e)),
        (ErrorCode::Validation, Some("peti"))
    );

    // Deadline from the solver: no tx, no save.
    let mut store = MockStore::new();
    store.expect_snapshot().returning(|_| Ok(silver_snapshot()));
    store.expect_save().never();
    let mut engine = MockAllocEngine::new();
    engine.expect_solve().returning(|_| Err(SolveErr::Deadline));
    let mut db = MockDb::new();
    db.expect_tx().never();
    let e = mocks(
        store,
        engine,
        db,
        MockExcessLedger::new(),
        MockLedger::new(),
    )
    .commit(&ctx(), run(2))
    .await
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Deadline);

    // save BAR_ALLOCATED: no post, no append, no commit.
    let e = save_or_append_fails(true).await;
    assert_eq!(e.code, ErrorCode::BarAllocated);
    // append fails: no commit.
    let e = save_or_append_fails(false).await;
    assert_eq!(e.code, ErrorCode::RetryExhausted);
}

async fn save_or_append_fails(at_save: bool) -> Error {
    let mut store = MockStore::new();
    store.expect_snapshot().returning(|_| Ok(silver_snapshot()));
    let mut engine = MockAllocEngine::new();
    engine.expect_solve().returning(|_| Ok(silver_plan()));
    let mut db = MockDb::new();
    db.expect_tx().times(1).returning(|| {
        let mut tx = MockTx::new();
        tx.expect_commit().never();
        Ok(Box::new(tx) as Box<dyn Tx>)
    });
    let mut excess = MockExcessLedger::new();
    let mut ledger = MockLedger::new();
    if at_save {
        store
            .expect_save()
            .returning(|_, _| Err(err(ErrorCode::BarAllocated)));
        excess.expect_post().never();
        ledger.expect_append().never();
    } else {
        store.expect_save().returning(|_, rows| {
            Ok(rows
                .iter()
                .zip(1..)
                .map(|(r, id)| SavedAllocation {
                    alloc_id: AllocationId::new(id),
                    bar_id: r.bar_id,
                })
                .collect())
        });
        excess
            .expect_post()
            .times(2)
            .returning(|_, _| Ok(toolaah_types::ExcessEntryId::new(1)));
        ledger
            .expect_append()
            .times(1)
            .returning(|_, _| Err(err(ErrorCode::RetryExhausted)));
    }
    mocks(store, engine, db, excess, ledger)
        .commit(&ctx(), run(2))
        .await
        .unwrap_err()
}

#[tokio::test]
async fn commit_errors_typed_zero_writes() {
    fake_cases().await;
    store_bug_cases().await;
    mock_cases().await;
}
