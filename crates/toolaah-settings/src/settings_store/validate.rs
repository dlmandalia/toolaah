//! `set` input checks: the key is non-empty, the value is JSON, and `ai.chain.*` values match
//! `$defs/ai_chain` (0 to 4 steps) in contracts/schemas/settings.schema.json.

use serde_json::Value;
use toolaah_ports::{Error, ErrorCode, FieldErr};

const AI_CHAIN_PREFIX: &str = "ai.chain.";
const AI_CHAIN_MAX_STEPS: usize = 4;

/// Checks `key` and `value`; returns the parsed value.
pub(super) fn check(key: &str, value: &str) -> Result<Value, Error> {
    if key.is_empty() {
        return Err(invalid("key", "non_empty", "setting key is empty"));
    }
    let parsed: Value = serde_json::from_str(value)
        .map_err(|_| invalid("value", "json", "setting value is not valid JSON"))?;
    if key.starts_with(AI_CHAIN_PREFIX) && !is_ai_chain(&parsed) {
        return Err(invalid(
            "value",
            "ai_chain",
            "ai.chain value must be 0 to 4 {provider, cap_ms} steps with a null last cap_ms",
        ));
    }
    Ok(parsed)
}

fn invalid(path: &'static str, rule: &'static str, detail: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new(path, rule));
    e
}

/// 0 to 4 steps, each exactly `{provider: non-empty string, cap_ms: integer >= 1 | null}`, the last
/// `cap_ms` null. An empty chain means the job's AI is off.
fn is_ai_chain(v: &Value) -> bool {
    let Some(steps) = v.as_array() else {
        return false;
    };
    let Some((last, rest)) = steps.split_last() else {
        return true;
    };
    steps.len() <= AI_CHAIN_MAX_STEPS
        && rest.iter().all(is_step)
        && is_step(last)
        && last.get("cap_ms").is_some_and(Value::is_null)
}

fn is_step(step: &Value) -> bool {
    let Some(obj) = step.as_object() else {
        return false;
    };
    let provider_ok = obj
        .get("provider")
        .and_then(Value::as_str)
        .is_some_and(|p| !p.is_empty());
    let cap_ok = obj
        .get("cap_ms")
        .is_some_and(|c| c.is_null() || c.as_u64().is_some_and(|ms| ms >= 1));
    obj.len() == 2 && provider_ok && cap_ok
}
