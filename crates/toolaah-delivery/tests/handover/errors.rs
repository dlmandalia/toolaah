//! Every failure point returns a typed `toolaah_ports::Error` and writes nothing (all or nothing).

use std::sync::Arc;

use toolaah_delivery::handover::{AllocState, Handover, HandoverRow};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{AllocationId, TradeId, Version};

use crate::fake::Fake;
use crate::{
    DO_DATE, HANDOVER_DATE, MockDb, MockStore, MockTx, aid, assert_code, block_on, ctx, err,
};

const T1: TradeId = TradeId::new(1);

/// A fake with ids 1..=6 in the given states, all on trade `T1` at `DO_DATE`.
fn fake_with(states: &[AllocState]) -> Fake {
    let fake = Fake::default();
    fake.add_trade(T1, 10_000);
    for (n, state) in (1..).zip(states) {
        fake.add_row(aid(n), T1, *state, 1_000);
    }
    fake
}

/// Runs a handover on `fake` and asserts `code` and that no committed row changed.
fn fake_case(fake: &Fake, ids: Vec<AllocationId>, code: ErrorCode) {
    let before = fake.snapshot();
    assert_code(
        block_on(fake.handover().handover(&ctx(), ids, HANDOVER_DATE)),
        code,
    );
    assert_eq!(fake.snapshot(), before, "committed rows changed on {code}");
    assert_eq!(fake.state().commits, 0);
}

/// Same as `fake_case`, but the error must be `want` exactly (passed through unchanged).
fn fake_pass_through(fake: &Fake, ids: Vec<AllocationId>, want: Error) {
    let before = fake.snapshot();
    let got = block_on(fake.handover().handover(&ctx(), ids, HANDOVER_DATE));
    assert_eq!(got, Err(want));
    assert_eq!(fake.snapshot(), before);
    assert_eq!(fake.state().commits, 0);
}

type Step<T> = Option<Result<T, Error>>;

/// Mocks for one call. A `None` step must never run.
fn mocked(
    tx: Step<()>,
    lock: Step<Vec<HandoverRow>>,
    release: Step<()>,
    commit: Step<()>,
) -> Handover<MockStore> {
    let mut db = MockDb::new();
    let mut store = MockStore::new();
    db.expect_quorum_probe().never();
    match tx {
        None => {
            db.expect_tx().never();
        }
        Some(Err(e)) => {
            db.expect_tx().times(1).return_once(move || Err(e));
        }
        Some(Ok(())) => {
            let mut mtx = MockTx::new();
            match commit {
                None => {
                    mtx.expect_commit().never();
                }
                Some(r) => {
                    mtx.expect_commit().times(1).return_once(move || r);
                }
            }
            db.expect_tx()
                .times(1)
                .return_once(move || Ok(Box::new(mtx)));
        }
    }
    match lock {
        None => {
            store.expect_lock().never();
        }
        Some(r) => {
            store.expect_lock().times(1).return_once(move |_, _| r);
        }
    }
    match release {
        None => {
            store.expect_release().never();
        }
        Some(r) => {
            store
                .expect_release()
                .times(1)
                .return_once(move |_, _, _| r);
        }
    }
    Handover::new(store, Arc::new(db))
}

fn row(id: i64, state: AllocState) -> HandoverRow {
    HandoverRow {
        id: aid(id),
        trade_id: T1,
        state,
        delivery_date: DO_DATE,
        version: Version::INITIAL,
    }
}

fn run(core: Handover<MockStore>, ids: Vec<AllocationId>) -> Result<(), Error> {
    block_on(core.handover(&ctx(), ids, HANDOVER_DATE))
}

#[test]
fn handover_errors_typed_zero_writes() {
    use AllocState::{Billed, Committed, Preview, Received, Released, Reversed};

    // Empty list: VALIDATION on `allocations`, no tx.
    let fake = fake_with(&[Committed]);
    fake_case(&fake, vec![], ErrorCode::Validation);
    assert_eq!(fake.state().tx_opened, 0);
    let e = run(mocked(None, None, None, None), vec![]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(e.fields.iter().any(|f| f.path == "allocations"), "{e:?}");

    // Duplicate id: VALIDATION on `allocations`, no tx.
    let fake = fake_with(&[Committed, Billed]);
    fake_case(&fake, vec![aid(1), aid(2), aid(1)], ErrorCode::Validation);
    assert_eq!(fake.state().tx_opened, 0);
    let e = run(mocked(None, None, None, None), vec![aid(2), aid(2)]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(e.fields.iter().any(|f| f.path == "allocations"), "{e:?}");

    // db.tx() QUORUM_LOST: unchanged, no lock.
    let fake = fake_with(&[Committed]);
    fake.state().tx_err = Some(err(ErrorCode::QuorumLost));
    fake_pass_through(&fake, vec![aid(1)], err(ErrorCode::QuorumLost));
    assert!(fake.state().lock_calls.is_empty());
    let got = run(
        mocked(Some(Err(err(ErrorCode::QuorumLost))), None, None, None),
        vec![aid(1)],
    );
    assert_eq!(got, Err(err(ErrorCode::QuorumLost)));

    // lock error: unchanged, no release, no commit.
    let fake = fake_with(&[Committed]);
    fake.state().lock_err = Some(err(ErrorCode::QuorumLost));
    fake_pass_through(&fake, vec![aid(1)], err(ErrorCode::QuorumLost));
    assert!(fake.state().release_calls.is_empty());
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Err(err(ErrorCode::QuorumLost))),
            None,
            None,
        ),
        vec![aid(1)],
    );
    assert_eq!(got, Err(err(ErrorCode::QuorumLost)));

    // Unknown id: NOT_FOUND, no release.
    let fake = fake_with(&[Committed]);
    fake_case(&fake, vec![aid(1), aid(99)], ErrorCode::NotFound);
    assert!(fake.state().release_calls.is_empty());
    let got = run(
        mocked(Some(Ok(())), Some(Ok(vec![row(1, Committed)])), None, None),
        vec![aid(1), aid(99)],
    );
    assert_code(got, ErrorCode::NotFound);

    // PREVIEW and REVERSED rows: VALIDATION.
    for state in [Preview, Reversed] {
        let fake = fake_with(&[state]);
        fake_case(&fake, vec![aid(1)], ErrorCode::Validation);
        assert!(fake.state().release_calls.is_empty());
        let got = run(
            mocked(Some(Ok(())), Some(Ok(vec![row(1, state)])), None, None),
            vec![aid(1)],
        );
        assert_code(got, ErrorCode::Validation);
    }

    // RELEASED and RECEIVED rows: RELEASED_LOCKED, the recorded date is kept.
    for state in [Released, Received] {
        let fake = fake_with(&[state]);
        fake_case(&fake, vec![aid(1)], ErrorCode::ReleasedLocked);
        assert_eq!(fake.row(aid(1)).delivery_date, DO_DATE);
        assert_eq!(fake.row(aid(1)).state, state);
        let got = run(
            mocked(Some(Ok(())), Some(Ok(vec![row(1, state)])), None, None),
            vec![aid(1)],
        );
        assert_code(got, ErrorCode::ReleasedLocked);
    }

    // Mixed list: one valid COMMITTED row plus one REVERSED row; the valid row is unchanged too.
    let fake = fake_with(&[Committed, Reversed]);
    fake_case(&fake, vec![aid(2), aid(1)], ErrorCode::Validation);
    assert_eq!(fake.row(aid(1)).state, Committed);
    assert_eq!(fake.row(aid(1)).delivery_date, DO_DATE);

    // release VERSION_STALE (the fake's own version check): unchanged, no commit.
    let fake = fake_with(&[Committed, Billed]);
    fake.state().stale_lock = true;
    fake_case(&fake, vec![aid(1), aid(2)], ErrorCode::VersionStale);
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Ok(vec![row(1, Committed)])),
            Some(Err(err(ErrorCode::VersionStale))),
            None,
        ),
        vec![aid(1)],
    );
    assert_eq!(got, Err(err(ErrorCode::VersionStale)));

    // release INTERNAL: unchanged, no commit.
    let fake = fake_with(&[Committed, Billed]);
    fake.state().release_err = Some(err(ErrorCode::Internal));
    fake_pass_through(&fake, vec![aid(1), aid(2)], err(ErrorCode::Internal));
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Ok(vec![row(1, Committed)])),
            Some(Err(err(ErrorCode::Internal))),
            None,
        ),
        vec![aid(1)],
    );
    assert_eq!(got, Err(err(ErrorCode::Internal)));

    // lock returns an id that was not requested: INTERNAL, no release.
    let fake = fake_with(&[Committed, Committed]);
    fake.state().lock_extra = vec![row(2, Committed)];
    fake_case(&fake, vec![aid(1)], ErrorCode::Internal);
    assert!(fake.state().release_calls.is_empty());
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Ok(vec![row(1, Committed), row(2, Committed)])),
            None,
            None,
        ),
        vec![aid(1)],
    );
    assert_code(got, ErrorCode::Internal);

    // lock returns the same row twice: INTERNAL, no release.
    let fake = fake_with(&[Committed]);
    fake.state().lock_extra = vec![row(1, Committed)];
    fake_case(&fake, vec![aid(1)], ErrorCode::Internal);
    assert!(fake.state().release_calls.is_empty());
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Ok(vec![row(1, Committed), row(1, Committed)])),
            None,
            None,
        ),
        vec![aid(1)],
    );
    assert_code(got, ErrorCode::Internal);

    // tx.commit() HELD: returned unchanged, nothing committed.
    let fake = fake_with(&[Committed, Billed]);
    fake.state().commit_err = Some(err(ErrorCode::Held));
    fake_pass_through(&fake, vec![aid(1), aid(2)], err(ErrorCode::Held));
    let got = run(
        mocked(
            Some(Ok(())),
            Some(Ok(vec![row(1, Committed)])),
            Some(Ok(())),
            Some(Err(err(ErrorCode::Held))),
        ),
        vec![aid(1)],
    );
    assert_eq!(got, Err(err(ErrorCode::Held)));
}
