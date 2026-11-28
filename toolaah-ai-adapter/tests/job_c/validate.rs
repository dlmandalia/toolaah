//! Hand-written checks: the §1 strict-schema rules, a small validator for the
//! keywords the strict schemas use, and the Requirement 6 answer rules.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// Schema property names that would let the model ask for an action (§8).
pub const ACTION_WORDS: &[&str] = &["action", "send", "approve", "pay", "command"];

/// Checks the §1 strict rules on every object node of `schema`. On failure
/// returns the JSON pointer of the node and the broken rule.
pub fn check_strict(schema: &Value) -> Result<(), (String, String)> {
    let root = schema
        .as_object()
        .ok_or_else(|| ("#".to_string(), "root is not a JSON object".to_string()))?;
    if root.get("type") != Some(&Value::String("object".to_string())) {
        return Err(("#".to_string(), "root type is not \"object\"".to_string()));
    }
    strict_node(root, "#")
}

fn strict_node(node: &Map<String, Value>, path: &str) -> Result<(), (String, String)> {
    let fail = |reason: &str| Err((path.to_string(), reason.to_string()));
    if node.contains_key("patternProperties") {
        return fail("patternProperties is a free map");
    }
    let types = type_names(node.get("type"));
    if let Some(Value::Array(list)) = node.get("type") {
        if !types.contains("null") {
            return fail("a type array must contain \"null\"");
        }
        if list.len() != types.len() {
            return fail("type array has a repeated or non-string entry");
        }
        if let Some(Value::Array(options)) = node.get("enum")
            && !options.contains(&Value::Null)
        {
            return fail("a nullable enum must list null");
        }
    }
    if types.contains("object") {
        let Some(Value::Object(props)) = node.get("properties") else {
            return fail("object without properties");
        };
        if node.get("additionalProperties") != Some(&Value::Bool(false)) {
            return fail("additionalProperties is not false");
        }
        let Some(Value::Array(required)) = node.get("required") else {
            return fail("object without required");
        };
        let mut listed = BTreeSet::new();
        for key in required {
            let Some(key) = key.as_str() else {
                return fail("required holds a non-string");
            };
            if !listed.insert(key) {
                return fail("required lists a key twice");
            }
        }
        let keys: BTreeSet<&str> = props.keys().map(String::as_str).collect();
        if listed != keys {
            return Err((
                path.to_string(),
                format!("required {listed:?} differs from properties {keys:?}"),
            ));
        }
        for (key, child) in props {
            let child_path = format!("{path}/properties/{key}");
            let Some(child) = child.as_object() else {
                return Err((child_path, "property schema is not an object".to_string()));
            };
            strict_node(child, &child_path)?;
        }
    } else if node.contains_key("properties") || node.contains_key("additionalProperties") {
        return fail("properties on a node whose type is not object");
    }
    if types.contains("array") {
        let Some(Value::Object(items)) = node.get("items") else {
            return fail("array without an items schema");
        };
        strict_node(items, &format!("{path}/items"))?;
    }
    Ok(())
}

fn type_names(ty: Option<&Value>) -> BTreeSet<&str> {
    match ty {
        Some(Value::String(one)) => BTreeSet::from([one.as_str()]),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        _ => BTreeSet::new(),
    }
}

/// Every property name anywhere in `schema`.
pub fn property_names(schema: &Value, out: &mut Vec<String>) {
    match schema {
        Value::Object(node) => {
            if let Some(Value::Object(props)) = node.get("properties") {
                out.extend(props.keys().cloned());
            }
            for child in node.values() {
                property_names(child, out);
            }
        }
        Value::Array(list) => {
            for child in list {
                property_names(child, out);
            }
        }
        _ => {}
    }
}

/// Validates `value` against a strict schema (`type`, `enum`, `properties`,
/// `required`, `additionalProperties:false`, `items`). Paths read like
/// `allocations[0].weight_kg`, the same form as `unsure_fields`.
pub fn validate_instance(
    schema: &Value,
    value: &Value,
    path: &str,
) -> Result<(), (String, String)> {
    let fail = |reason: String| Err((shown(path), reason));
    let types = type_names(schema.get("type"));
    if !types.is_empty() && !types.iter().any(|ty| has_type(value, ty)) {
        return fail(format!("expected type {types:?}, got {value}"));
    }
    if let Some(Value::Array(options)) = schema.get("enum")
        && !options.contains(value)
    {
        return fail(format!("{value} is not in the enum"));
    }
    if let Value::Object(fields) = value {
        let empty = Map::new();
        let props = schema
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        for key in fields.keys() {
            if !props.contains_key(key) {
                return Err((join(path, key), "key is not in the schema".to_string()));
            }
        }
        if let Some(Value::Array(required)) = schema.get("required") {
            for key in required.iter().filter_map(Value::as_str) {
                if !fields.contains_key(key) {
                    return Err((join(path, key), "required key is missing".to_string()));
                }
            }
        }
        for (key, child) in fields {
            if let Some(child_schema) = props.get(key) {
                validate_instance(child_schema, child, &join(path, key))?;
            }
        }
    }
    if let (Value::Array(list), Some(items)) = (value, schema.get("items")) {
        for (i, child) in list.iter().enumerate() {
            validate_instance(items, child, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

fn has_type(value: &Value, ty: &str) -> bool {
    match ty {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn shown(path: &str) -> String {
    if path.is_empty() {
        "$".to_string()
    } else {
        path.to_string()
    }
}

/// Checks the `{input}` object: `{"file":..,"sheets":[{"name":..,"csv":..}]}`
/// with unique sheet names. Returns the sheets as (name, csv) pairs.
pub fn check_input(input: &Value) -> Result<Vec<(String, String)>, (String, String)> {
    let fail = |path: &str, reason: &str| Err((path.to_string(), reason.to_string()));
    let Some(root) = input.as_object() else {
        return fail("input", "not an object");
    };
    if root.len() != 2 || !root.get("file").is_some_and(Value::is_string) {
        return fail("input", "needs exactly a string file and a sheets array");
    }
    let Some(Value::Array(list)) = root.get("sheets") else {
        return fail("input.sheets", "not an array");
    };
    let mut sheets = Vec::new();
    for (i, sheet) in list.iter().enumerate() {
        let path = format!("input.sheets[{i}]");
        let Some(sheet) = sheet.as_object() else {
            return fail(&path, "not an object");
        };
        match (sheet.len(), sheet.get("name"), sheet.get("csv")) {
            (2, Some(Value::String(name)), Some(Value::String(csv))) => {
                if sheets
                    .iter()
                    .any(|(seen, _): &(String, String)| seen == name)
                {
                    return fail(&path, "sheet name repeated");
                }
                sheets.push((name.clone(), csv.clone()));
            }
            _ => return fail(&path, "needs exactly a string name and a string csv"),
        }
    }
    Ok(sheets)
}

/// The CSV records of one sheet; line `n` (1-based) is `lines[n - 1]`.
pub fn csv_lines(csv: &str) -> Vec<&str> {
    let body = csv.strip_suffix('\n').unwrap_or(csv);
    if body.is_empty() {
        Vec::new()
    } else {
        body.split('\n').collect()
    }
}

/// Requirement 6: the answer matches the schema and the extra rules on
/// confidence, dates, rows, sheets and `unsure_fields`.
pub fn check_answer(schema: &Value, answer: &Value, input: &Value) -> Result<(), (String, String)> {
    validate_instance(schema, answer, "")?;
    let sheets = check_input(input)?;
    let unsure: BTreeSet<&str> = answer
        .get("unsure_fields")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    check_unit(answer.pointer("/confidence/layout"), "confidence.layout")?;
    check_date(answer.get("delivery_date"), "delivery_date")?;
    let allocations = answer
        .get("allocations")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (i, row) in allocations.iter().enumerate() {
        let at = |field: &str| format!("allocations[{i}].{field}");
        check_unit(row.get("conf"), &at("conf"))?;
        check_date(row.get("booking_date"), &at("booking_date"))?;
        let sheet = row.get("sheet").and_then(Value::as_str).unwrap_or_default();
        let Some((_, csv)) = sheets.iter().find(|(name, _)| name == sheet) else {
            return Err((at("sheet"), format!("{sheet:?} is not an input sheet")));
        };
        if let Some(line_no) = row.get("row").and_then(Value::as_u64) {
            let lines = csv_lines(csv);
            let line = usize::try_from(line_no)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| lines.get(n));
            let Some(line) = line else {
                return Err((
                    at("row"),
                    format!("row {line_no} is not a line of sheet {sheet:?}"),
                ));
            };
            if let Some(bar) = row.get("bar_no").and_then(Value::as_str)
                && !line.contains(bar)
            {
                return Err((
                    at("row"),
                    format!("line {line_no} of {sheet:?} does not hold bar {bar:?}"),
                ));
            }
        }
        if let Some(fields) = row.as_object() {
            for (field, value) in fields {
                if value.is_null() && !unsure.contains(at(field).as_str()) {
                    return Err((
                        at(field),
                        "null field missing from unsure_fields".to_string(),
                    ));
                }
            }
        }
        let conf = row.get("conf").and_then(Value::as_f64).unwrap_or_default();
        let prefix = format!("allocations[{i}].");
        if conf < 0.7 && !unsure.iter().any(|entry| entry.starts_with(&prefix)) {
            return Err((
                at("conf"),
                "conf below 0.7 but no unsure_fields entry".to_string(),
            ));
        }
    }
    Ok(())
}

fn check_unit(value: Option<&Value>, path: &str) -> Result<(), (String, String)> {
    match value.and_then(Value::as_f64) {
        Some(x) if (0.0..=1.0).contains(&x) => Ok(()),
        _ => Err((
            path.to_string(),
            "must be a number between 0 and 1".to_string(),
        )),
    }
}

fn check_date(value: Option<&Value>, path: &str) -> Result<(), (String, String)> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(text)) if is_date(text) => Ok(()),
        _ => Err((
            path.to_string(),
            "date must be DD-MM-YYYY or null".to_string(),
        )),
    }
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let [day, month, year] = parts.as_slice() else {
        return false;
    };
    if !(digits(day, 2) && digits(month, 2) && digits(year, 4)) {
        return false;
    }
    let day: u32 = day.parse().unwrap_or_default();
    let month: u32 = month.parse().unwrap_or_default();
    (1..=31).contains(&day) && (1..=12).contains(&month)
}
