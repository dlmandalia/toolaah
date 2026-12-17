//! CR-083 (ADR-025): the default `ai.chain.*` values have no `local` step, and a Settings change
//! that adds `local` back still validates.

use std::sync::Arc;

use serde_json::Value;
use toolaah_ports::{ErrorCode, Settings};

use crate::{CHAIN3, Plan, assert_setting, block_on, json, row, store, ui_ctx, v};

const KEYS: [&str; 3] = [
    "ai.chain.wa_intent",
    "ai.chain.doc_extract",
    "ai.chain.allot_extract",
];
/// An explicit cloud chain: the two cloud steps, no `local`.
const CHAIN2: &str =
    r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null}]"#;
const ONE: &str = r#"[{"provider":"local","cap_ms":null}]"#;

fn schema() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/schemas/settings.schema.json"
    );
    json(&std::fs::read_to_string(path).unwrap())
}

/// One `set` of `key` from v1 to v2.
fn set(key: &str, value: &str, plan: Plan) -> Result<toolaah_ports::Setting, toolaah_ports::Error> {
    let (s, _) = store(vec![row(key, 1, ONE)], plan);
    let port: Arc<dyn Settings> = Arc::new(s);
    block_on(port.set(&ui_ctx(), key, v(1), value.to_owned()))
}

#[test]
fn default_chains_have_no_local_step_and_validate() {
    let schema = schema();
    for key in KEYS {
        let default = &schema["properties"][key]["default"];
        let steps = default.as_array().unwrap();
        assert!(
            steps.iter().all(|s| s["provider"] != "local"),
            "{key} default has a local step: {default}"
        );
        let got = set(key, &default.to_string(), Plan::ok(Some(v(1))));
        assert_setting(got, key, 2, &default.to_string());
    }
}

#[test]
fn explicit_cloud_chain_validates() {
    for key in KEYS {
        assert_setting(set(key, CHAIN2, Plan::ok(Some(v(1)))), key, 2, CHAIN2);
    }
}

#[test]
fn settings_change_adding_local_still_validates() {
    let four = r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":1500},{"provider":"mock","cap_ms":500},{"provider":"local","cap_ms":null}]"#;
    for key in KEYS {
        for value in [CHAIN3, four] {
            assert_setting(set(key, value, Plan::ok(Some(v(1)))), key, 2, value);
        }
    }
    let local_capped = r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":12000}]"#;
    let five = r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":1500},{"provider":"mock","cap_ms":500},{"provider":"other","cap_ms":500},{"provider":"local","cap_ms":null}]"#;
    for key in KEYS {
        for value in [local_capped, five] {
            let e = set(key, value, Plan::none()).unwrap_err();
            assert_eq!(e.code, ErrorCode::Validation, "{key} = {value}");
            assert_eq!(e.fields.len(), 1, "{key} = {value}");
            assert_eq!(e.fields[0].path, "value", "{key} = {value}");
        }
    }
}
