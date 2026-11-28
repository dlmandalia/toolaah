//! The `ArcSwap` snapshot: it changes only after a successful commit, readers see whole
//! `(version, value)` pairs, and concurrent sets of different keys keep each other's updates.
//!
//! The crate has no async runtime dependency, so concurrent readers and writers are std threads
//! driving the ready-on-first-poll mock futures with `block_on`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use toolaah_clock::FakeClock;
use toolaah_ports::{ErrorCode, MockDb, MockLedger, MockTx, Settings};
use toolaah_settings::settings_store::SettingsStore;
use toolaah_types::{EventSeq, Version};

use crate::{MockRows, NOW, Plan, assert_setting, block_on, err, row, store, ui_ctx, v};

#[test]
fn settings_store_snapshot_updates_after_commit() {
    let (s, _) = store(vec![row("k", 4, "[1]")], Plan::ok(Some(v(4))));
    assert_setting(s.get("k"), "k", 4, "[1]");
    let got = block_on(s.set(&ui_ctx(), "k", v(4), r#"{"b":[2]}"#.to_owned()));
    assert_setting(got, "k", 5, r#"{"b":[2]}"#);
    assert_setting(s.get("k"), "k", 5, r#"{"b":[2]}"#);
}

#[test]
fn settings_store_snapshot_unchanged_on_append_or_commit_failure() {
    let fail_append = Plan {
        append: Some(Err(err(ErrorCode::Internal))),
        commit: None,
        ..Plan::ok(Some(v(4)))
    };
    let fail_commit = Plan {
        commit: Some(Err(err(ErrorCode::Held))),
        ..Plan::ok(Some(v(4)))
    };
    for plan in [fail_append, fail_commit] {
        let (s, seen) = store(vec![row("k", 4, "[1]"), row("other", 1, "0")], plan);
        assert!(block_on(s.set(&ui_ctx(), "k", v(4), "[2]".to_owned())).is_err());
        assert_eq!(seen.commits(), 0);
        assert_setting(s.get("k"), "k", 4, "[1]");
        assert_setting(s.get("other"), "other", 1, "0");
    }
}

/// A store whose mocks act like a DB holding one current version per key; every call succeeds.
fn live_store(keys: &[&str]) -> SettingsStore {
    let db_rows: Arc<Mutex<HashMap<String, i32>>> = Arc::default();
    let initial: Vec<_> = keys.iter().map(|k| row(k, 1, &value(1))).collect();
    for k in keys {
        db_rows.lock().unwrap().insert((*k).to_owned(), 1);
    }

    let mut db = MockDb::new();
    db.expect_tx().returning(|| {
        let mut tx = MockTx::new();
        tx.expect_commit().times(1).returning(|| Ok(()));
        Ok(Box::new(tx))
    });
    let mut rows = MockRows::new();
    rows.expect_latest_all()
        .times(1)
        .return_once(move || Ok(initial));
    let cur = Arc::clone(&db_rows);
    rows.expect_current_version()
        .returning(move |_, key| Ok(cur.lock().unwrap().get(key).copied().map(Version::new)));
    let ins = Arc::clone(&db_rows);
    rows.expect_insert().returning(move |_, row| {
        ins.lock().unwrap().insert(row.key.clone(), row.ver.get());
        Ok(())
    });
    let mut ledger = MockLedger::new();
    ledger
        .expect_append()
        .returning(|_, _| Ok(EventSeq::new(1)));

    block_on(SettingsStore::load(
        Arc::new(db),
        Arc::new(rows),
        Arc::new(ledger),
        Arc::new(FakeClock::new(NOW)),
    ))
    .unwrap()
}

/// The value the tests write at version `n`, so a reader can check the pair matches.
fn value(n: i32) -> String {
    format!(r#"{{"n":{n}}}"#)
}

#[test]
fn settings_store_snapshot_concurrent_readers_see_whole_pairs() {
    const SETS: i32 = 300;
    let s = live_store(&["k"]);
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let readers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut last = 0;
                    let mut reads = 0u64;
                    while !done.load(Ordering::Acquire) || reads == 0 {
                        let got = s.get("k").unwrap();
                        let n = got.version.get();
                        assert!((1..=SETS + 1).contains(&n), "unknown version {n}");
                        assert_eq!(got.value, value(n), "torn pair at version {n}");
                        assert!(n >= last, "version went back from {last} to {n}");
                        last = n;
                        reads += 1;
                    }
                    last
                })
            })
            .collect();
        for n in 1..=SETS {
            let got = block_on(s.set(&ui_ctx(), "k", v(n), value(n + 1))).unwrap();
            assert_eq!(got.version, v(n + 1));
        }
        done.store(true, Ordering::Release);
        for r in readers {
            assert!(r.join().unwrap() <= SETS + 1);
        }
    });
    assert_setting(s.get("k"), "k", SETS + 1, &value(SETS + 1));
}

#[test]
fn settings_store_snapshot_keeps_sets_of_different_keys() {
    const SETS: i32 = 200;
    let s = live_store(&["x", "y", "z"]);
    thread::scope(|scope| {
        for key in ["x", "y"] {
            let s = &s;
            scope.spawn(move || {
                for n in 1..=SETS {
                    block_on(s.set(&ui_ctx(), key, v(n), value(n + 1))).unwrap();
                }
            });
        }
    });
    assert_setting(s.get("x"), "x", SETS + 1, &value(SETS + 1));
    assert_setting(s.get("y"), "y", SETS + 1, &value(SETS + 1));
    assert_setting(s.get("z"), "z", 1, &value(1));
}
