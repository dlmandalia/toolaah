//! `check-fixtures`: validates `contracts/fixtures/**` against the contract.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use regex::Regex;
use serde_json::{Value, json};

use crate::contract::{CORE, Contract, Operation, SchemaAt};

const ENDPOINTS: &str = "contracts/fixtures/endpoints";
const PRD: &str = "contracts/fixtures/prd";
/// Keeps an operation directory with no body files in git.
const KEEP: &str = ".gitkeep";
/// The PRD fixtures Requirement 8 names.
const PRD_FILES: &[&str] = &[
    "fr-15-tolerance.json",
    "fr-45-rounding.json",
    "fr-58-spot.json",
];
const DATE: &str = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$";
const DATE_TIME: &str =
    r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]+)?(Z|[+-][0-9]{2}:[0-9]{2})$";

/// One failure: the repo-relative file and what is wrong with it.
pub type Failure = (String, String);

/// Every failure in the fixtures, in a stable order.
pub fn check_fixtures(c: &Contract) -> Result<Vec<Failure>, String> {
    let v = Validator {
        c,
        regexes: RefCell::new(BTreeMap::new()),
    };
    let ops = c.operations()?;
    let mut fails = Vec::new();
    endpoints(c, &v, &ops, &mut fails)?;
    prd(c, &v, &ops, &mut fails)?;
    Ok(fails)
}

/// Sorted names of the entries in a repo-relative directory.
fn entries(c: &Contract, dir: &str) -> Result<Option<Vec<String>>, String> {
    let Ok(read) = fs::read_dir(c.root.join(dir)) else {
        return Ok(None);
    };
    let mut names = Vec::new();
    for entry in read {
        let entry = entry.map_err(|e| format!("reading {dir}: {e}"))?;
        names.push(
            entry
                .file_name()
                .into_string()
                .map_err(|n| format!("{dir}: {n:?} is not UTF-8"))?,
        );
    }
    names.sort();
    Ok(Some(names))
}

/// Parses a fixture file, or records why it cannot be read.
fn load(c: &Contract, file: &str, fails: &mut Vec<Failure>) -> Option<Value> {
    let parsed = fs::read_to_string(c.root.join(file))
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}")));
    parsed.map_err(|e| fails.push((file.to_string(), e))).ok()
}

fn endpoints(
    c: &Contract,
    v: &Validator,
    ops: &[Operation],
    fails: &mut Vec<Failure>,
) -> Result<(), String> {
    let Some(names) = entries(c, ENDPOINTS)? else {
        fails.push((format!("{ENDPOINTS}/"), "missing directory".to_string()));
        return Ok(());
    };
    for name in &names {
        if !ops.iter().any(|op| op.id == *name) || !c.root.join(ENDPOINTS).join(name).is_dir() {
            fails.push((
                format!("{ENDPOINTS}/{name}"),
                "not an operation directory of the contract".to_string(),
            ));
        }
    }
    for op in ops {
        let dir = format!("{ENDPOINTS}/{}", op.id);
        let Some(present) = entries(c, &dir)? else {
            fails.push((format!("{dir}/"), "missing operation directory".to_string()));
            continue;
        };
        let expected: Vec<(&str, &SchemaAt)> = [
            ("request.json", &op.request),
            ("response.json", &op.response),
        ]
        .into_iter()
        .filter_map(|(name, schema)| schema.as_ref().map(|s| (name, s)))
        .collect();
        for name in &present {
            if name != KEEP && !expected.iter().any(|(want, _)| want == name) {
                fails.push((
                    format!("{dir}/{name}"),
                    format!("unexpected file; {} has no JSON body for it", op.id),
                ));
            }
        }
        for (name, schema) in expected {
            let file = format!("{dir}/{name}");
            if !present.iter().any(|p| p == name) {
                fails.push((file, "missing".to_string()));
                continue;
            }
            if let Some(value) = load(c, &file, fails) {
                for e in v.validate(schema, &value, "") {
                    fails.push((file.clone(), e));
                }
            }
        }
    }
    Ok(())
}

fn prd(
    c: &Contract,
    v: &Validator,
    ops: &[Operation],
    fails: &mut Vec<Failure>,
) -> Result<(), String> {
    let names = entries(c, PRD)?.unwrap_or_default();
    for want in PRD_FILES {
        if !names.iter().any(|n| n == want) {
            fails.push((format!("{PRD}/{want}"), "missing".to_string()));
        }
    }
    let source = Regex::new(r"^02-prd\.md FR-[0-9]+$").map_err(|e| e.to_string())?;
    for name in names {
        let file = format!("{PRD}/{name}");
        if !name.ends_with(".json") {
            fails.push((file, "not a .json fixture".to_string()));
            continue;
        }
        let Some(value) = load(c, &file, fails) else {
            continue;
        };
        if !value["id"].is_string() {
            fails.push((file.clone(), "no string `id`".to_string()));
        }
        if !value["source"].as_str().is_some_and(|s| source.is_match(s)) {
            fails.push((
                file.clone(),
                "`source` is not \"02-prd.md FR-nn\"".to_string(),
            ));
        }
        let mut walk = PrdWalk {
            v,
            ops,
            errors: Vec::new(),
            checked: 0,
        };
        walk.walk(&value, "");
        if walk.checked == 0 {
            walk.errors
                .push("names no operation, problem or wire-format value to check".to_string());
        }
        fails.extend(walk.errors.into_iter().map(|e| (file.clone(), e)));
    }
    Ok(())
}

/// Checks a PRD fixture: `operation` + `request` against that operation's
/// request schema, `problem` against `Problem`, and `*_paise`, `*_e4` and
/// `qty`/`*_qty` values against `Money`, `DecimalE4` and `Qty`.
struct PrdWalk<'a> {
    v: &'a Validator<'a>,
    ops: &'a [Operation],
    errors: Vec<String>,
    checked: usize,
}

impl PrdWalk<'_> {
    fn named(&mut self, name: &str, value: &Value, path: &str) {
        let schema = SchemaAt {
            doc: CORE.to_string(),
            schema: json!({"$ref": format!("#/components/schemas/{name}")}),
        };
        self.errors.extend(self.v.validate(&schema, value, path));
        self.checked += 1;
    }

    fn walk(&mut self, value: &Value, path: &str) {
        match value {
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.walk(item, &format!("{path}/{i}"));
                }
            }
            Value::Object(map) => {
                if let (Some(id), Some(request)) = (
                    map.get("operation").and_then(Value::as_str),
                    map.get("request"),
                ) {
                    match self.ops.iter().find(|op| op.id == id) {
                        None => self
                            .errors
                            .push(format!("{path}/operation: no operation {id}")),
                        Some(Operation { request: None, .. }) => self
                            .errors
                            .push(format!("{path}/operation: {id} has no JSON request body")),
                        Some(Operation {
                            request: Some(schema),
                            ..
                        }) => {
                            self.errors.extend(self.v.validate(
                                schema,
                                request,
                                &format!("{path}/request"),
                            ));
                            self.checked += 1;
                        }
                    }
                }
                if let Some(problem) = map.get("problem") {
                    self.named("Problem", problem, &format!("{path}/problem"));
                }
                for (key, child) in map {
                    let at = format!("{path}/{key}");
                    if key.ends_with("_paise") {
                        self.named("Money", child, &at);
                    } else if key.ends_with("_e4") {
                        self.named("DecimalE4", child, &at);
                    } else if key == "qty" || key.ends_with("_qty") {
                        self.named("Qty", child, &at);
                    }
                    self.walk(child, &at);
                }
            }
            _ => {}
        }
    }
}

/// A JSON Schema check for the keywords the contract uses (Requirement 7).
pub struct Validator<'a> {
    c: &'a Contract,
    regexes: RefCell<BTreeMap<String, Regex>>,
}

fn here(path: &str) -> &str {
    if path.is_empty() { "(root)" } else { path }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn type_ok(ty: &str, value: &Value) -> bool {
    match ty {
        "number" => value.is_number(),
        other => kind(value) == other,
    }
}

impl Validator<'_> {
    /// Every way `value` breaks `schema`, each prefixed with its JSON path.
    pub fn validate(&self, schema: &SchemaAt, value: &Value, path: &str) -> Vec<String> {
        let mut errs = Vec::new();
        self.check(&schema.doc, &schema.schema, value, path, &mut errs);
        errs
    }

    fn matches(&self, pattern: &str, text: &str) -> Result<bool, String> {
        let mut cache = self.regexes.borrow_mut();
        if !cache.contains_key(pattern) {
            let re = Regex::new(pattern).map_err(|e| format!("pattern {pattern:?}: {e}"))?;
            cache.insert(pattern.to_string(), re);
        }
        Ok(cache[pattern].is_match(text))
    }

    fn passes(&self, doc: &str, schema: &Value, value: &Value, path: &str) -> bool {
        let mut errs = Vec::new();
        self.check(doc, schema, value, path, &mut errs);
        errs.is_empty()
    }

    fn check(&self, doc: &str, schema: &Value, value: &Value, path: &str, errs: &mut Vec<String>) {
        let Value::Object(s) = schema else {
            if *schema == Value::Bool(false) {
                errs.push(format!("{}: no value is allowed here", here(path)));
            }
            return;
        };
        let at = here(path);
        if let Some(reference) = s.get("$ref").and_then(Value::as_str) {
            match self.c.resolve(doc, reference) {
                Ok((doc, target)) => self.check(&doc, target, value, path, errs),
                Err(e) => errs.push(e),
            }
        }
        if value.is_null() && s.get("nullable") == Some(&Value::Bool(true)) {
            return;
        }
        if let Some(ty) = s.get("type") {
            let types: Vec<&str> = match ty {
                Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
                other => other.as_str().into_iter().collect(),
            };
            if !types.iter().any(|t| type_ok(t, value)) {
                errs.push(format!(
                    "{at}: expected {}, got {} {value}",
                    types.join(" or "),
                    kind(value)
                ));
                return;
            }
        }
        if let Some(Value::Array(allowed)) = s.get("enum")
            && !allowed.contains(value)
        {
            errs.push(format!(
                "{at}: {value} is not one of {}",
                Value::Array(allowed.clone())
            ));
        }
        if let Some(constant) = s.get("const")
            && constant != value
        {
            errs.push(format!("{at}: {value} is not {constant}"));
        }
        match value {
            Value::String(text) => self.check_string(s, text, at, errs),
            Value::Number(n) => {
                if s.get("format").and_then(Value::as_str) == Some("int64") && !n.is_i64() {
                    errs.push(format!("{at}: {n} is not an int64"));
                }
                let n = n.as_f64().unwrap_or_default();
                if let Some(min) = s.get("minimum").and_then(Value::as_f64)
                    && n < min
                {
                    errs.push(format!("{at}: {n} is below the minimum {min}"));
                }
                if let Some(max) = s.get("maximum").and_then(Value::as_f64)
                    && n > max
                {
                    errs.push(format!("{at}: {n} is above the maximum {max}"));
                }
            }
            Value::Array(items) => self.check_array(doc, s, items, path, errs),
            Value::Object(map) => {
                for key in s
                    .get("required")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(key) = key.as_str()
                        && !map.contains_key(key)
                    {
                        errs.push(format!("{at}: missing required property `{key}`"));
                    }
                }
                let props = s.get("properties").and_then(Value::as_object);
                for (key, child) in map {
                    let child_path = format!("{path}/{key}");
                    if let Some(prop) = props.and_then(|p| p.get(key)) {
                        self.check(doc, prop, child, &child_path, errs);
                    } else if let Some(extra) = s.get("additionalProperties") {
                        if *extra == Value::Bool(false) {
                            errs.push(format!("{at}: unknown property `{key}`"));
                        } else {
                            self.check(doc, extra, child, &child_path, errs);
                        }
                    }
                }
            }
            Value::Null | Value::Bool(_) => {}
        }
        for sub in s
            .get("allOf")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            self.check(doc, sub, value, path, errs);
        }
        if let Some(Value::Array(alts)) = s.get("anyOf")
            && !alts.iter().any(|alt| self.passes(doc, alt, value, path))
        {
            errs.push(format!("{at}: {value} matches none of the anyOf schemas"));
        }
        if let Some(Value::Array(alts)) = s.get("oneOf") {
            let count = alts
                .iter()
                .filter(|alt| self.passes(doc, alt, value, path))
                .count();
            if count != 1 {
                errs.push(format!(
                    "{at}: {value} matches {count} of the oneOf schemas, not exactly 1"
                ));
            }
        }
        if let Some(not) = s.get("not")
            && self.passes(doc, not, value, path)
        {
            errs.push(format!("{at}: {value} matches a `not` schema"));
        }
    }

    fn check_string(
        &self,
        s: &serde_json::Map<String, Value>,
        text: &str,
        at: &str,
        errs: &mut Vec<String>,
    ) {
        let len = text.chars().count() as u64;
        if let Some(min) = s.get("minLength").and_then(Value::as_u64)
            && len < min
        {
            errs.push(format!("{at}: {text:?} is shorter than {min}"));
        }
        if let Some(max) = s.get("maxLength").and_then(Value::as_u64)
            && len > max
        {
            errs.push(format!("{at}: {text:?} is longer than {max}"));
        }
        let format = match s.get("format").and_then(Value::as_str) {
            Some("date") => Some(DATE),
            Some("date-time") => Some(DATE_TIME),
            _ => None,
        };
        let patterns = s
            .get("pattern")
            .and_then(Value::as_str)
            .into_iter()
            .chain(format);
        for pattern in patterns {
            match self.matches(pattern, text) {
                Ok(true) => {}
                Ok(false) => errs.push(format!("{at}: {text:?} does not match {pattern:?}")),
                Err(e) => errs.push(e),
            }
        }
    }

    fn check_array(
        &self,
        doc: &str,
        s: &serde_json::Map<String, Value>,
        items: &[Value],
        path: &str,
        errs: &mut Vec<String>,
    ) {
        let at = here(path);
        let len = items.len() as u64;
        if let Some(min) = s.get("minItems").and_then(Value::as_u64)
            && len < min
        {
            errs.push(format!("{at}: {len} items, fewer than {min}"));
        }
        if let Some(max) = s.get("maxItems").and_then(Value::as_u64)
            && len > max
        {
            errs.push(format!("{at}: {len} items, more than {max}"));
        }
        if s.get("uniqueItems") == Some(&Value::Bool(true))
            && items
                .iter()
                .enumerate()
                .any(|(i, a)| items[i + 1..].contains(a))
        {
            errs.push(format!("{at}: items are not unique"));
        }
        let prefix = s
            .get("prefixItems")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        for (i, (schema, item)) in prefix.iter().zip(items).enumerate() {
            self.check(doc, schema, item, &format!("{path}/{i}"), errs);
        }
        if let Some(schema) = s.get("items") {
            for (i, item) in items.iter().enumerate().skip(prefix.len()) {
                self.check(doc, schema, item, &format!("{path}/{i}"), errs);
            }
        }
    }
}
