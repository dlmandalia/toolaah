//! CR-182 (G7 W1): the default `ai.chain.*` value is the empty chain (AI off, no cloud or `local`
//! step), a fresh store has no built-in fallback chain, and a Settings change can still turn cloud
//! or `local` AI on.

use std::sync::Arc;

use serde_json::Value;
use toolaah_ports::{ErrorCode, Settings};

use crate::{CHAIN3, Plan, assert_setting, block_on, json, row, store, ui_ctx, v};

const KEYS: [&str; 3] = [
    "ai.chain.wa_intent",
    "ai.chain.doc_extract",
    "ai.chain.allot_extract",
];
/// An explicit cloud chain: `openai:gpt-6-luna` capped at 3000 ms, then `claude:haiku`.
const CLOUD: &str =
    r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null}]"#;
const LOCAL: &str = r#"[{"provider":"local","cap_ms":null}]"#;

fn schema() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/schemas/settings.schema.json"
    );
    json(&std::fs::read_to_string(path).unwrap())
}

/// One `set` of `key` from v1 to v2.
fn set(key: &str, value: &str) -> Result<toolaah_ports::Setting, toolaah_ports::Error> {
    let (s, _) = store(vec![row(key, 1, LOCAL)], Plan::ok(Some(v(1))));
    let port: Arc<dyn Settings> = Arc::new(s);
    block_on(port.set(&ui_ctx(), key, v(1), value.to_owned()))
}

#[test]
fn schema_default_is_the_empty_chain() {
    let schema = schema();
    for key in KEYS {
        let default = &schema["properties"][key]["default"];
        let steps = default.as_array().unwrap();
        assert!(
            steps.iter().all(|s| {
                let p = s["provider"].as_str().unwrap_or_default();
                !p.starts_with("openai:") && !p.starts_with("claude:") && p != "local"
            }),
            "{key} default has a cloud or local step: {default}"
        );
        assert_eq!(default, &json("[]"), "{key}");
    }
}

#[test]
fn fresh_store_has_no_fallback_chain() {
    let (s, seen) = store(vec![], Plan::none());
    let port: Arc<dyn Settings> = Arc::new(s);
    for key in KEYS {
        assert_eq!(
            port.get(key).unwrap_err().code,
            ErrorCode::NotFound,
            "{key}"
        );
    }
    assert!(seen.calls().is_empty());
}

#[test]
fn empty_chain_sets() {
    for key in KEYS {
        assert_setting(set(key, "[]"), key, 2, "[]");
    }
}

#[test]
fn cloud_and_local_chains_still_set() {
    for key in KEYS {
        for value in [CLOUD, CHAIN3, LOCAL] {
            assert_setting(set(key, value), key, 2, value);
        }
    }
}
