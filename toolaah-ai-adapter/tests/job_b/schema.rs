// Hand-written strict-schema checker and validator for the keywords the
// docs/ai-prompts.md §5 schema uses: type, enum, required, properties,
// additionalProperties, items. No dependency beyond serde_json.

use serde_json::{Map, Value};

use crate::bundle::PromptError;

const KEYWORDS: [&str; 6] = [
    "type",
    "enum",
    "required",
    "properties",
    "additionalProperties",
    "items",
];

/// The `type` keyword as a list, whether written as a string or an array.
fn types(node: &Map<String, Value>, path: &str) -> Result<Vec<String>, PromptError> {
    let not_strict = || PromptError::NotStrict {
        path: format!("{path}/type"),
    };
    match node.get("type") {
        Some(Value::String(t)) => Ok(vec![t.clone()]),
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .map(|t| t.as_str().map(str::to_owned).ok_or_else(not_strict))
            .collect(),
        _ => Err(not_strict()),
    }
}

/// §1 strict rules at every level: root object; every property in `required`;
/// `additionalProperties:false`; nullable = a `type` array holding "null";
/// no object without `properties` (no free maps).
pub fn check_strict(schema: &Value) -> Result<(), PromptError> {
    let root_types = match schema.as_object() {
        Some(node) => types(node, "")?,
        None => vec![],
    };
    if root_types != ["object"] {
        return Err(PromptError::NotStrict {
            path: "/".to_owned(),
        });
    }
    check_node(schema, "")
}

fn check_node(schema: &Value, path: &str) -> Result<(), PromptError> {
    let not_strict = |at: &str| PromptError::NotStrict {
        path: format!("{path}{at}"),
    };
    let node = schema.as_object().ok_or_else(|| not_strict("/"))?;
    if let Some(key) = node.keys().find(|k| !KEYWORDS.contains(&k.as_str())) {
        return Err(not_strict(&format!("/{key}")));
    }
    let types = types(node, path)?;
    if let Some(Value::Array(values)) = node.get("enum") {
        if values.iter().any(Value::is_null) && !types.iter().any(|t| t == "null") {
            return Err(not_strict("/enum"));
        }
    } else if node.contains_key("enum") {
        return Err(not_strict("/enum"));
    }
    if types.iter().any(|t| t == "object") {
        let props = node
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| not_strict("/properties"))?;
        if node.get("additionalProperties") != Some(&Value::Bool(false)) {
            return Err(not_strict("/additionalProperties"));
        }
        let required = node
            .get("required")
            .and_then(Value::as_array)
            .ok_or_else(|| not_strict("/required"))?;
        let mut req: Vec<&str> = required.iter().filter_map(Value::as_str).collect();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        req.sort_unstable();
        keys.sort_unstable();
        if req.len() != required.len() || req != keys {
            return Err(not_strict("/required"));
        }
        for (name, prop) in props {
            check_node(prop, &format!("{path}/properties/{name}"))?;
        }
    } else if node.contains_key("properties")
        || node.contains_key("required")
        || node.contains_key("additionalProperties")
    {
        return Err(not_strict("/properties"));
    }
    if types.iter().any(|t| t == "array") {
        let items = node.get("items").ok_or_else(|| not_strict("/items"))?;
        check_node(items, &format!("{path}/items"))?;
    } else if node.contains_key("items") {
        return Err(not_strict("/items"));
    }
    Ok(())
}

fn type_matches(t: &str, value: &Value) -> bool {
    match t {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => false,
    }
}

/// Validates `value` against a schema that already passed `check_strict`.
/// The error names the JSON path of the first failure.
pub fn validate(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let node = schema
        .as_object()
        .ok_or_else(|| format!("{path}: schema node is not an object"))?;
    let types = types(node, path).map_err(|e| format!("{e:?}"))?;
    if !types.iter().any(|t| type_matches(t, value)) {
        return Err(format!("{path}: {value} is not of type {types:?}"));
    }
    if let Some(Value::Array(allowed)) = node.get("enum")
        && !allowed.contains(value)
    {
        return Err(format!("{path}: {value} is not in enum"));
    }
    if let (Some(obj), Some(Value::Object(props))) = (value.as_object(), node.get("properties")) {
        if let Some(Value::Array(required)) = node.get("required") {
            for key in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(format!("{path}: missing required key {key}"));
                }
            }
        }
        for (key, field) in obj {
            match props.get(key) {
                Some(prop) => validate(prop, field, &format!("{path}.{key}"))?,
                None => return Err(format!("{path}: extra key {key}")),
            }
        }
    }
    if let (Some(list), Some(items)) = (value.as_array(), node.get("items")) {
        for (i, item) in list.iter().enumerate() {
            validate(items, item, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}
