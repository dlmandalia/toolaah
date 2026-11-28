//! `SettingsStore` used through `Arc<dyn toolaah_ports::Settings>` against the mocks.

use std::sync::Arc;

use toolaah_ports::{ErrorCode, Settings};

use crate::{CHAIN3, Plan, assert_setting, block_on, json, row, store, ui_ctx, v};

#[test]
fn settings_store_implements_port_against_mock() {
    latest_version_per_key_after_load();
    first_write_of_new_key_is_version_1();
    other_keys_accept_any_json();
    valid_ai_chain_succeeds();
}

/// `get` after `load` returns the latest version per key, even if `latest_all` repeats a key.
fn latest_version_per_key_after_load() {
    let (s, _) = store(
        vec![
            row("a", 1, "1"),
            row("a", 3, "3"),
            row("a", 2, "2"),
            row("b", 1, r#"{"x":true}"#),
        ],
        Plan::none(),
    );
    let port: Arc<dyn Settings> = Arc::new(s);
    assert_setting(port.get("a"), "a", 3, "3");
    assert_setting(port.get("b"), "b", 1, r#"{"x":true}"#);
}

/// A key with no rows is at version 0; `expected = 0` creates version 1 with `before = None`.
fn first_write_of_new_key_is_version_1() {
    let (s, seen) = store(vec![], Plan::ok(None));
    let port: Arc<dyn Settings> = Arc::new(s);
    assert_eq!(port.get("new.key").unwrap_err().code, ErrorCode::NotFound);

    let got = block_on(port.set(&ui_ctx(), "new.key", v(0), "42".to_owned()));
    assert_setting(got, "new.key", 1, "42");

    let events = seen.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].before, None);
    assert_eq!(events[0].version, v(1));
    assert_eq!(
        json(events[0].after.as_deref().unwrap()),
        json(r#"{"value":42,"version":1}"#)
    );
    assert_eq!(events[0].msg_id, None);
    assert_setting(port.get("new.key"), "new.key", 1, "42");
}

/// A non-`ai.chain.*` key accepts any JSON value.
fn other_keys_accept_any_json() {
    for value in ["42", r#"{"a":1}"#, "null", r#""text""#, "[1,2]", "true"] {
        let (s, _) = store(vec![row("misc", 1, "0")], Plan::ok(Some(v(1))));
        let port: Arc<dyn Settings> = Arc::new(s);
        let got = block_on(port.set(&ui_ctx(), "misc", v(1), value.to_owned()));
        assert_setting(got, "misc", 2, value);
    }
}

/// Valid `ai.chain.*` values of 1, 3 and 4 steps succeed.
fn valid_ai_chain_succeeds() {
    let one = r#"[{"provider":"local","cap_ms":null}]"#;
    let four = r#"[{"provider":"a","cap_ms":1},{"provider":"b","cap_ms":null},{"provider":"c","cap_ms":500},{"provider":"d","cap_ms":null}]"#;
    for value in [CHAIN3, one, four] {
        let (s, _) = store(
            vec![row("ai.chain.wa_intent", 1, one)],
            Plan::ok(Some(v(1))),
        );
        let port: Arc<dyn Settings> = Arc::new(s);
        let got = block_on(port.set(&ui_ctx(), "ai.chain.wa_intent", v(1), value.to_owned()));
        assert_setting(got, "ai.chain.wa_intent", 2, value);
    }
}
