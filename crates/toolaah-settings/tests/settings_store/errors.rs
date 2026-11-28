//! Every failure returns a typed `toolaah_ports::Error`, never commits and leaves the snapshot as it was.

use std::sync::Arc;

use toolaah_clock::FakeClock;
use toolaah_ports::{Error, ErrorCode, MockDb, MockLedger, Settings};
use toolaah_settings::settings_store::SettingsStore;

use crate::{MockRows, NOW, Plan, Seen, assert_setting, block_on, err, row, store, ui_ctx, v};

const KEY: &str = "misc";
const CHAIN: &str = "ai.chain.wa_intent";
const OLD_CHAIN: &str = r#"[{"provider":"local","cap_ms":null}]"#;

/// Runs one `set` of `key` at `expected` on a store holding `KEY` v2 and `CHAIN` v1.
fn run(plan: Plan, key: &str, expected: i32, value: &str) -> (Error, SettingsStore, Arc<Seen>) {
    let (s, seen) = store(
        vec![row(KEY, 2, r#""old""#), row(CHAIN, 1, OLD_CHAIN)],
        plan,
    );
    let got = block_on(s.set(&ui_ctx(), key, v(expected), value.to_owned()));
    (got.unwrap_err(), s, seen)
}

/// No commit happened and both keys still read their old version.
fn assert_untouched(s: &SettingsStore, seen: &Seen) {
    assert_eq!(seen.commits(), 0);
    assert_setting(s.get(KEY), KEY, 2, r#""old""#);
    assert_setting(s.get(CHAIN), CHAIN, 1, OLD_CHAIN);
}

/// A `Validation` error on `path` with no port call at all.
fn assert_validation(key: &str, value: &str, path: &str) {
    let (e, s, seen) = run(Plan::none(), key, 1, value);
    assert_eq!(e.code, ErrorCode::Validation, "{key} = {value}");
    assert_eq!(e.fields.len(), 1, "{key} = {value}");
    assert_eq!(e.fields[0].path, path, "{key} = {value}");
    assert!(seen.calls().is_empty(), "{key} = {value}");
    assert_untouched(&s, &seen);
}

#[test]
fn settings_store_errors_typed_zero_writes() {
    get_unknown_key_is_not_found();
    stale_expected_is_version_stale();
    invalid_json_is_validation();
    bad_ai_chain_is_validation();
    empty_key_is_validation();
    injected_failures_pass_through();
    version_overflow_is_internal();
    snapshot_behind_db_is_internal();
    load_error_builds_no_store();
}

fn get_unknown_key_is_not_found() {
    let (s, seen) = store(
        vec![row(KEY, 2, r#""old""#), row(CHAIN, 1, OLD_CHAIN)],
        Plan::none(),
    );
    assert_eq!(s.get("nope").unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(s.get("").unwrap_err().code, ErrorCode::NotFound);
    assert!(seen.calls().is_empty());
    assert_untouched(&s, &seen);
}

fn stale_expected_is_version_stale() {
    for expected in [0, 1, 3] {
        let plan = Plan {
            tx: Some(Ok(())),
            current: Some(Ok(Some(v(2)))),
            insert: None,
            append: None,
            commit: None,
        };
        let (e, s, seen) = run(plan, KEY, expected, r#""new""#);
        assert_eq!(e.code, ErrorCode::VersionStale);
        assert_eq!(seen.calls(), ["tx", "current_version"]);
        assert_untouched(&s, &seen);
    }
    // A key with no rows is at version 0, so expecting 1 is stale.
    let plan = Plan {
        tx: Some(Ok(())),
        current: Some(Ok(None)),
        insert: None,
        append: None,
        commit: None,
    };
    let (e, s, seen) = run(plan, "brand.new", 1, "1");
    assert_eq!(e.code, ErrorCode::VersionStale);
    assert_eq!(s.get("brand.new").unwrap_err().code, ErrorCode::NotFound);
    assert_untouched(&s, &seen);
}

fn invalid_json_is_validation() {
    for value in ["", "{", "not json", r#"{"a":1"#, "[1,]", "1 2"] {
        assert_validation(KEY, value, "value");
        assert_validation(CHAIN, value, "value");
    }
}

fn bad_ai_chain_is_validation() {
    let bad = [
        // empty array
        "[]",
        // 5 items
        r#"[{"provider":"a","cap_ms":1},{"provider":"b","cap_ms":1},{"provider":"c","cap_ms":1},{"provider":"d","cap_ms":1},{"provider":"e","cap_ms":null}]"#,
        // last cap_ms not null
        r#"[{"provider":"a","cap_ms":3000}]"#,
        r#"[{"provider":"a","cap_ms":null},{"provider":"b","cap_ms":10}]"#,
        // cap_ms 0 and negative
        r#"[{"provider":"a","cap_ms":0},{"provider":"b","cap_ms":null}]"#,
        r#"[{"provider":"a","cap_ms":-5},{"provider":"b","cap_ms":null}]"#,
        // cap_ms not an integer
        r#"[{"provider":"a","cap_ms":1.5},{"provider":"b","cap_ms":null}]"#,
        r#"[{"provider":"a","cap_ms":"100"},{"provider":"b","cap_ms":null}]"#,
        // empty or non-string provider
        r#"[{"provider":"","cap_ms":null}]"#,
        r#"[{"provider":7,"cap_ms":null}]"#,
        // extra property
        r#"[{"provider":"a","cap_ms":null,"x":1}]"#,
        // missing keys
        r#"[{"provider":"a"}]"#,
        r#"[{"cap_ms":null}]"#,
        // item not an object
        r#"["local"]"#,
        // not an array
        r#"{"provider":"a","cap_ms":null}"#,
        "42",
        "null",
        r#""local""#,
    ];
    for value in bad {
        assert_validation(CHAIN, value, "value");
    }
}

fn empty_key_is_validation() {
    assert_validation("", "1", "key");
}

fn injected_failures_pass_through() {
    let tx_err = err(ErrorCode::QuorumLost);
    let cur_err = err(ErrorCode::RetryExhausted);
    let ins_err = err(ErrorCode::Internal);
    let app_err = err(ErrorCode::Busy);
    let com_err = err(ErrorCode::Held);
    let cases = [
        (
            Plan {
                tx: Some(Err(tx_err.clone())),
                ..Plan::none()
            },
            tx_err,
            vec!["tx"],
        ),
        (
            Plan {
                tx: Some(Ok(())),
                current: Some(Err(cur_err.clone())),
                ..Plan::none()
            },
            cur_err,
            vec!["tx", "current_version"],
        ),
        (
            Plan {
                tx: Some(Ok(())),
                current: Some(Ok(Some(v(2)))),
                insert: Some(Err(ins_err.clone())),
                ..Plan::none()
            },
            ins_err,
            vec!["tx", "current_version", "insert"],
        ),
        (
            Plan {
                tx: Some(Ok(())),
                current: Some(Ok(Some(v(2)))),
                insert: Some(Ok(())),
                append: Some(Err(app_err.clone())),
                commit: None,
            },
            app_err,
            vec!["tx", "current_version", "insert", "append"],
        ),
        (
            Plan {
                commit: Some(Err(com_err.clone())),
                ..Plan::ok(Some(v(2)))
            },
            com_err,
            vec!["tx", "current_version", "insert", "append", "commit"],
        ),
    ];
    for (plan, want, calls) in cases {
        let (e, s, seen) = run(plan, KEY, 2, r#""new""#);
        assert_eq!(e, want);
        assert_eq!(seen.calls(), calls);
        assert_untouched(&s, &seen);
    }
}

fn version_overflow_is_internal() {
    let plan = Plan {
        tx: Some(Ok(())),
        current: Some(Ok(Some(v(i32::MAX)))),
        ..Plan::none()
    };
    let (e, s, seen) = run(plan, KEY, i32::MAX, "1");
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(seen.calls(), ["tx", "current_version"]);
    assert_untouched(&s, &seen);
}

/// The DB is at a version the snapshot does not hold, so no correct `before` exists: nothing is written.
fn snapshot_behind_db_is_internal() {
    let plan = Plan {
        tx: Some(Ok(())),
        current: Some(Ok(Some(v(3)))),
        ..Plan::none()
    };
    let (e, s, seen) = run(plan, KEY, 3, "1");
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(seen.calls(), ["tx", "current_version"]);
    assert_untouched(&s, &seen);
}

fn load_error_builds_no_store() {
    let want = err(ErrorCode::RetryExhausted);
    let mut rows = MockRows::new();
    let w = want.clone();
    rows.expect_latest_all()
        .times(1)
        .return_once(move || Err(w));
    rows.expect_current_version().never();
    rows.expect_insert().never();
    let mut db = MockDb::new();
    db.expect_tx().never();
    let mut ledger = MockLedger::new();
    ledger.expect_append().never();
    let got = block_on(SettingsStore::load(
        Arc::new(db),
        Arc::new(rows),
        Arc::new(ledger),
        Arc::new(FakeClock::new(NOW)),
    ));
    assert_eq!(got.err(), Some(want));
}
